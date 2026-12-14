//! True branching compositor DAG (`scene_core::compositor::dag`,
//! kernels K-CMP1.1 + K-CMP1.2a + K-CMP1.3).
//!
//! Evolves the linear `super::nodes::CompositorGraph` chain into a free-form
//! DAG with typed sockets (`Float`/`Color`/`Vector`/`Image`/`Bundle`,
//! mirroring Blender's compositor socket taxonomy at pin `065ab41f`),
//! deterministic topological evaluation, and `[CHECK]`-prefixed validation
//! errors for duplicate ids, unknown nodes/sockets, socket-type mismatches,
//! multiple drivers, cycles, and missing inputs.
//!
//! K-CMP1.2a adds Blender-style structure on top of the flat DAG:
//! `GroupInstance` (embedded sub-DAG template with `GroupInput`/`GroupOutput`
//! boundaries), `RepeatZone` (bounded iteration with carried sockets),
//! `BundleCreate`/`Unbundle` (closure-style typed bundles), and `Split`
//! (A/B wipe). Templates are embedded per instance (`Box<DagTemplate>`), so
//! group recursion is structurally impossible in serialized data; evaluation
//! still enforces a nesting-depth cap of 32 as a safety net. A shared named
//! template registry (Blender group-datablock semantics) can replace the
//! embedding additively later without changing evaluation.
//!
//! Evaluation runs on the CPU Float32 evaluator by default, or on the
//! GPU compute backend (`DagEvalBackend::Gpu`, K-CMP1.3) routing the six
//! image ops through `core/render-gpu`'s `compositor_pass`; structural
//! kinds always run on the CPU orchestrator. `File Output` lives in
//! K-CMP1.2b (`super::file_output`); pipeline/viewport wiring is K-CMP1.4.
//!
//! Image kernels delegate to `super::nodes::apply_node` so the numeric
//! definitions stay single-sourced in `nodes.rs`; the legacy linear
//! `CompositorGraph` API is unchanged (additive API only).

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

/// Typed DAG socket category (Blender compositor socket types).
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

/// One evaluated socket payload travelling along DAG links.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DagValue {
    Float(f32),
    Color([f32; 4]),
    Vector([f32; 3]),
    Image(FloatImage),
    /// Closure-style named bundle of typed values (K-CMP1.2a).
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

/// Named typed socket declaration (template interface entries, bundle fields).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DagSocketDecl {
    pub name: String,
    #[serde(default)]
    pub socket_type: SocketType,
}

/// Nested DAG template: interface declarations + body DAG whose
/// `GroupInput`/`GroupOutput` boundary nodes must match the declarations
/// exactly (names and types), validated on every use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DagTemplate {
    pub inputs: Vec<DagSocketDecl>,
    pub outputs: Vec<DagSocketDecl>,
    pub dag: Box<CompositorDag>,
}

/// A/B wipe axis for `DagNodeKind::Split`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitAxis {
    Horizontal,
    #[default]
    Vertical,
}

/// DAG node kinds: AOV/constant sources, the six existing image kernels
/// re-expressed with explicit sockets, the pass-through `Viewer` sink, and
/// the K-CMP1.2a structural kinds (groups, repeat zone, bundles, split).
/// Full input/glare/keying suites are K-CMP2..K-CMP7.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DagNodeKind {
    /// Image source reading one named AOV from the evaluation inputs.
    AovImageInput { channel: AovChannel },
    /// Constant float source (`value` output socket).
    ValueInput { value: f32 },
    /// Constant RGBA color source (`color` output socket).
    ColorInput { color: [f32; 4] },
    /// Constant XYZ vector source (`vector` output socket).
    VectorInput { vector: [f32; 3] },
    /// Blur (`image` in/out, K-CMP3.1): `Box` delegates to the legacy
    /// separable kernel `CompNode::Blur`; `FastGaussian`/`Gaussian` use
    /// the truncated Gaussian kernel (`sigma`); `Bokeh` convolves with
    /// the linked `bokeh` image luminance; `VariableSize` gathers a
    /// per-pixel box radius `round(size.r * sigma)`.
    Blur {
        radius: usize,
        #[serde(default)]
        blur_type: BlurType,
        #[serde(default = "default_blur_sigma")]
        sigma: f32,
    },
    /// Dilate/erode (`image` in/out): `Step` delegates to the legacy
    /// kernel `CompNode::DilateErode`; `Distance` gathers a disc of
    /// radius `distance`; `Feather` softens the alpha edge over
    /// `distance` px via jump-flood signed distance (K-CMP3.4).
    DilateErode {
        iterations: usize,
        erode: bool,
        #[serde(default)]
        mode: DilateErodeMode,
        #[serde(default)]
        distance: f32,
    },
    /// Color Balance (`image` in/out, `factor` Float socket, K-CMP4.1):
    /// `LegacyLgg` (default) delegates to `CompNode::ColorBalance`;
    /// `LiftGammaGain`/`AscCdl`/`Whitepoint` are Blender pin-exact
    /// formulas in `algos` (CPU only; GPU supports Legacy only).
    ColorBalance {
        lift: [f32; 3],
        gamma: [f32; 3],
        gain: [f32; 3],
        #[serde(default)]
        mode: ColorBalanceMode,
        #[serde(default)]
        offset: [f32; 3],
        #[serde(default = "default_cdl_one3")]
        power: [f32; 3],
        #[serde(default = "default_cdl_one3")]
        slope: [f32; 3],
        #[serde(default = "default_filter_factor")]
        factor: f32,
        #[serde(default = "default_temp_6500")]
        input_temperature: f32,
        #[serde(default = "default_tint_10")]
        input_tint: f32,
        #[serde(default = "default_temp_6500")]
        output_temperature: f32,
        #[serde(default = "default_tint_10")]
        output_tint: f32,
    },
    /// Brightness/contrast (`image` in/out), delegated to `CompNode::BrightContrast`.
    BrightContrast { brightness: f32, contrast: f32 },
    /// Blend `image_a`/`image_b`; the `factor` float socket overrides
    /// `factor` when linked. Delegated to `CompNode::MixWith`.
    Mix {
        #[serde(default = "default_mix_factor")]
        factor: f32,
    },
    /// Multiply RGB by the `mask` image's red channel. Delegated to
    /// `CompNode::MaskMultiply`.
    MaskMultiply,
    /// Pass-through sink marking the backdrop output of a CPU evaluation.
    Viewer,
    /// Group-input boundary (only valid inside a `DagTemplate` body);
    /// emits the bound `value` output socket.
    GroupInput {
        name: String,
        #[serde(default)]
        socket_type: SocketType,
    },
    /// Group-output boundary (only valid inside a `DagTemplate` body);
    /// sink collecting the `value` input socket under `name`.
    GroupOutput {
        name: String,
        #[serde(default)]
        socket_type: SocketType,
    },
    /// Instantiates an embedded sub-DAG template; instance sockets are the
    /// template interface declarations.
    GroupInstance { template: Box<DagTemplate> },
    /// Executes `body` `iterations` times (must be >= 1); sockets named in
    /// `carried` feed their previous-iteration exit value into the next
    /// iteration's entry value. Instance sockets are the body interface.
    RepeatZone {
        iterations: usize,
        #[serde(default)]
        carried: Vec<String>,
        body: Box<DagTemplate>,
    },
    /// Collects the named field inputs into one `Bundle` value (`bundle` out).
    BundleCreate { fields: Vec<DagSocketDecl> },
    /// Splits a `Bundle` input (`bundle` in) into per-field outputs.
    Unbundle { fields: Vec<DagSocketDecl> },
    /// A/B wipe between `image_a` and `image_b` at `factor` (linked Float
    /// socket overrides `factor`, clamped to 0..=1). `Vertical`: A left of
    /// the wipe, B right (`x < factor * width` picks A). `Horizontal`: A
    /// above, B below (`y < factor * height`, row-major from the top row).
    Split {
        #[serde(default)]
        axis: SplitAxis,
        #[serde(default = "default_mix_factor")]
        factor: f32,
    },
    /// File Output sink (K-CMP1.2b, see `super::file_output`): PNG slots
    /// write one file each at `FileSlot::path`; EXR slots combine into one
    /// multi-layer file at `exr_path` (layer name = slot name, RGBA f32).
    /// No output sockets; evaluation performs the writes.
    FileOutput {
        slots: Vec<FileSlot>,
        #[serde(default)]
        exr_path: Option<String>,
    },
    /// Render Layers (K-CMP2.1): one named output socket per requested
    /// pass (`passes`), resolved from the evaluation context pass map.
    /// Missing passes are `[CHECK]` errors at evaluation time.
    RenderLayers { passes: Vec<String> },
    /// Constant-color image (`image` output); dimensions must be non-zero.
    BlankImage {
        width: u32,
        height: u32,
        color: [f32; 4],
    },
    /// Scene frame/time scalars (`frame` + `seconds` Float outputs).
    SceneTime,
    /// Selects `image_b` when the `switch` Float socket is non-zero
    /// (or `switch_default` when unlinked), else `image_a`.
    Switch {
        #[serde(default)]
        switch_default: bool,
    },
    /// Stereo view select (K-CMP2.1): `view` Float 0 picks `left`,
    /// any non-zero picks `right`.
    SwitchView,
    /// Depth combine (K-CMP2.1): per-pixel nearer-depth selection between
    /// `image_a`/`image_b` using the red channels of `depth_a`/`depth_b`
    /// (optionally box-blurred by `blur_radius` first). No x/y alignment
    /// shift in v1.
    DepthCombine {
        #[serde(default)]
        blur_radius: u32,
    },
    /// Relative-to-pixel conversion (K-CMP2.1): scalar `vector` input
    /// `(x, y, z)` in 0..=1 relative coords becomes
    /// `(x * width, y * height, z)` against the declared reference size.
    RelativeToPixel { width: u32, height: u32 },
    /// External image file (`image` output; `.exr` first layer RGBA or
    /// png/jpeg via the `image` crate). Path isolation is the caller's duty.
    Image { path: String },
    /// Image dimensions of the linked `image` (Float `width`/`height`
    /// outputs; aspect-ratio outputs deferred — not exposed by loaders).
    ImageInfo,
    /// Per-pixel normalized coordinates as an Image-typed field
    /// (deviation: Blender types this Vector; scalar vector fields are
    /// not in the value model yet). R = (x+0.5)/width, G = (y+0.5)/height,
    /// B = 0, A = 1 against the declared reference size.
    ImageCoordinates { width: u32, height: u32 },
    /// Procedural bokeh aperture image (K-CMP2.2): white inside the
    /// regular `blades`-gon (vertex angle `rotation_deg`, x scaled by
    /// `ratio`), black outside, alpha 1. `blades` must be >= 3.
    BokehImage {
        size: u32,
        blades: u32,
        rotation_deg: f32,
        ratio: f32,
    },
    /// Time remapping curve (K-CMP2.2): linked `time` Float evaluated
    /// through piecewise-linear `points` ([time, value] pairs, sorted by
    /// time at evaluation, ends clamped) to the `value` Float output.
    TimeCurve { points: Vec<[f32; 2]> },
    /// VSE strip metadata scalars from the evaluation context
    /// (`start_frame`/`end_frame`/`duration`/`channel` Float outputs);
    /// errors `[CHECK]` without strip context.
    StripInfo,
    /// Self-guided bilateral blur (K-CMP3.1; CPU backend only).
    BilateralBlur {
        sigma_color: f32,
        sigma_space: f32,
    },
    /// Directional blur (K-CMP3.1; CPU backend only): `Linear` along
    /// `angle_deg` spanning `distance` px, `Zoom` radial scaling about
    /// the center (distance = percent), `Spin` rotation about the center
    /// (distance = total degrees); `iterations` taps.
    DirectionalBlur {
        iterations: u32,
        angle_deg: f32,
        distance: f32,
        #[serde(default)]
        mode: DirectionalMode,
    },
    /// Blender-pin Filter kernels (K-CMP3.1; CPU backend only): edge
    /// kinds produce gradient magnitude, others plain convolution, both
    /// mixed with the original by `factor` (linked socket overrides).
    Filter {
        #[serde(default)]
        kind: FilterKind,
        #[serde(default = "default_filter_factor")]
        factor: f32,
    },
    /// General convolution with a row-major `kernel` (odd dimensions,
    /// center-anchored; K-CMP3.1 CPU backend only).
    Convolve {
        kernel: Vec<f32>,
        kernel_width: u32,
        kernel_height: u32,
    },
    /// Block-average pixelate (K-CMP3.1; CPU backend only).
    Pixelate { pixel_size: u32 },
    /// Hard quantization to `steps` levels on RGB (K-CMP3.1 CPU only).
    Posterize { steps: u32 },
    /// Glare/bloom with Blender Mix semantics (K-CMP3.2 CPU only):
    /// `mix` -1 = glare only, 0 = half, 1 = image only. `size` scales
    /// blur radii (fog/bloom octaves via `iterations`; streak length;
    /// ghost offsets; star length; sun-beam spread), `sun_x`/`sun_y`
    /// position SunBeams in 0..=1 image coords.
    Glare {
        #[serde(default)]
        glare_type: GlareType,
        #[serde(default = "default_glare_threshold")]
        threshold: f32,
        #[serde(default)]
        mix: f32,
        #[serde(default = "default_glare_size")]
        size: u32,
        #[serde(default = "default_one_u32")]
        streaks: u32,
        #[serde(default)]
        angle_deg: f32,
        #[serde(default = "default_glare_iterations")]
        iterations: u32,
        #[serde(default = "default_mix_factor")]
        sun_x: f32,
        #[serde(default = "default_mix_factor")]
        sun_y: f32,
    },
    /// Bokeh-shaped blur from a linked `bokeh` kernel image (K-CMP3.3
    /// CPU only; optional bounding mask deferred).
    BokehBlur,
    /// Depth-of-field defocus (K-CMP3.3 CPU only): per-pixel gather
    /// radius `clamp(|z - focus_z| * scale, 0, max_blur)` from the
    /// linked `z` depth image's red channel.
    Defocus {
        focus_z: f32,
        max_blur: f32,
        #[serde(default = "default_one_f32")]
        scale: f32,
    },
    /// Motion-vector blur (K-CMP3.3 CPU only): `samples` taps spread
    /// along the linked `vector` (R,G as pixel velocity) by `scale`.
    VectorBlur {
        #[serde(default = "default_vector_samples")]
        samples: u32,
        #[serde(default = "default_one_f32")]
        scale: f32,
    },
    /// Edge-aware anti-aliasing smoothing (K-CMP3.4 CPU only; SMAA
    /// stand-in without area tables, see `algos::smaa_edge_smooth`).
    AntiAliasing {
        #[serde(default = "default_smaa_threshold")]
        threshold: f32,
    },
    /// Denoise (K-CMP3.4 CPU only): v1 bilateral approximation;
    /// Blender's OIDN (albedo/normal-guided) is a documented deviation.
    Denoise {
        #[serde(default = "default_mix_factor")]
        sigma_color: f32,
        #[serde(default = "default_one_f32")]
        sigma_space: f32,
    },
    /// Median despeckle (K-CMP3.4 CPU only; documented approximation).
    Despeckle,
    /// Hole filling from the linked `mask` (red > 0.5 = hole) by BFS
    /// layer diffusion (K-CMP3.4 CPU only).
    Inpaint,
    /// Kuwahara painterly filter (K-CMP3.4 CPU only): classic quadrant
    /// variance selection, or gradient-rotated sectors (anisotropic).
    Kuwahara {
        #[serde(default)]
        mode: KuwaharaMode,
        #[serde(default = "default_kuwahara_radius")]
        radius: u32,
    },
    /// Blender Color Correction (K-CMP4.1 CPU only): per-band
    /// saturation/contrast/gamma/gain/offset weighted by mean level,
    /// master scaling, per-pixel `mask` (linked image R or scalar).
    ColorCorrection {
        #[serde(default)]
        master: ColorCorrectionBand,
        #[serde(default)]
        highlights: ColorCorrectionBand,
        #[serde(default)]
        midtones: ColorCorrectionBand,
        #[serde(default)]
        shadows: ColorCorrectionBand,
        #[serde(default = "default_start_midtones")]
        start_midtones: f32,
        #[serde(default = "default_end_midtones")]
        end_midtones: f32,
        #[serde(default = "default_true_cc")]
        apply_red: bool,
        #[serde(default = "default_true_cc")]
        apply_green: bool,
        #[serde(default = "default_true_cc")]
        apply_blue: bool,
        #[serde(default = "default_one_f32")]
        mask: f32,
    },
    /// Exposure in stops (K-CMP4.1 CPU only): RGB *= 2^exposure.
    Exposure { exposure: f32 },
    /// Levels statistics (K-CMP4.1 CPU only, Blender semantics):
    /// Float outputs mean/standard_deviation/minimum/maximum of the
    /// selected channel scalar.
    Levels {
        #[serde(default)]
        channel: LevelsChannel,
    },
    /// Global RGB min/max stretch to 0..=1 (K-CMP4.1 CPU only).
    Normalize,
    /// Tone mapping (K-CMP4.1 CPU only): RhSimple (key/balance/gamma)
    /// or R/D Photoreceptor (intensity/contrast/adaptations), pin-exact.
    ToneMap {
        #[serde(default)]
        tone_type: ToneMapType,
        #[serde(default = "default_tone_key")]
        key: f32,
        #[serde(default = "default_one_f32")]
        balance: f32,
        #[serde(default = "default_one_f32")]
        gamma: f32,
        #[serde(default)]
        intensity: f32,
        #[serde(default)]
        contrast: f32,
        #[serde(default)]
        light_adaptation: f32,
        #[serde(default)]
        chromatic_adaptation: f32,
    },
    /// Hue Correct (K-CMP4.2 CPU only): per-hue curves sampled at each
    /// pixel's hue (empty = identity constant 0.5 per Blender rules:
    /// hue offset = eval-0.5, saturation/value scaled by eval*2).
    HueCorrect {
        #[serde(default)]
        hue_curve: Vec<[f32; 2]>,
        #[serde(default)]
        saturation_curve: Vec<[f32; 2]>,
        #[serde(default)]
        value_curve: Vec<[f32; 2]>,
        #[serde(default = "default_filter_factor")]
        factor: f32,
    },
    /// HSV shift/scale (K-CMP4.2 CPU only): hue offset in turns,
    /// saturation/value scales, mixed by `factor`.
    Hsv {
        #[serde(default)]
        hue: f32,
        #[serde(default = "default_one_f32")]
        saturation: f32,
        #[serde(default = "default_one_f32")]
        value: f32,
        #[serde(default = "default_filter_factor")]
        factor: f32,
    },
    /// RGB Curves (K-CMP4.2 CPU only): black/white level remap, then
    /// per-channel curve, then master curve (empty = identity).
    RgbCurves {
        #[serde(default)]
        master: Vec<[f32; 2]>,
        #[serde(default)]
        red: Vec<[f32; 2]>,
        #[serde(default)]
        green: Vec<[f32; 2]>,
        #[serde(default)]
        blue: Vec<[f32; 2]>,
        #[serde(default)]
        black_level: f32,
        #[serde(default = "default_one_f32")]
        white_level: f32,
    },
    /// Alpha conversion (K-CMP4.3 CPU only): straight &lt;-&gt; premultiplied.
    AlphaConvert {
        #[serde(default)]
        premultiply: bool,
    },
    /// Alpha-over compositing (K-CMP4.3 CPU only) with Blender modes.
    AlphaOver {
        #[serde(default)]
        mode: AlphaOverMode,
        #[serde(default = "default_one_f32")]
        factor: f32,
    },
    /// Replace alpha from the linked `alpha` image red channel (K-CMP4.3 CPU).
    SetAlpha,
    /// Per-channel 1-x inversion including alpha (K-CMP4.3 CPU).
    Invert,
    /// Rec709 luminance grayscale (K-CMP4.3 CPU).
    RgbToBw,
    /// Combine four Float components into a Color (K-CMP4.3); linked
    /// Float sockets named per mode override `values`.
    CombineColor {
        #[serde(default)]
        mode: CombineMode,
        #[serde(default = "default_combine_values")]
        values: [f32; 4],
    },
    /// Separate a scalar Color into per-mode Float components (K-CMP4.3).
    SeparateColor {
        #[serde(default)]
        mode: CombineMode,
    },
    /// OCIO colorspace conversion via the render-cpu config (K-CMP4.3
    /// CPU only); empty `config_yaml` selects the built-in default config.
    ConvertColorSpace {
        #[serde(default = "default_colorspace_linear")]
        from: String,
        #[serde(default = "default_colorspace_srgb")]
        to: String,
        #[serde(default)]
        config_yaml: String,
    },
    /// Display view transform via render-cpu OCIO settings (K-CMP4.3 CPU).
    ConvertToDisplay {
        #[serde(default = "default_view_standard")]
        view: String,
        #[serde(default = "default_display_srgb")]
        display: String,
    },
    /// Normal vector to Color: (x, y, z) Floats -&gt; [x, y, z, 1] (K-CMP4.3).
    Normal,
    /// Axis-aligned/rotated box mask (K-CMP5.1 CPU only): white inside
    /// the fraction-sized box centered at (x, y) of the declared size.
    BoxMask {
        width: f32,
        height: f32,
        x: f32,
        y: f32,
        #[serde(default)]
        rotation_deg: f32,
        image_width: u32,
        image_height: u32,
    },
    /// Ellipse mask (K-CMP5.1 CPU only), same fields as `BoxMask`.
    EllipseMask {
        width: f32,
        height: f32,
        x: f32,
        y: f32,
        #[serde(default)]
        rotation_deg: f32,
        image_width: u32,
        image_height: u32,
    },
    /// Double-edge band: clamped `outer - inner` mask difference
    /// (K-CMP5.1 CPU only; thickness feathering deferred).
    DoubleEdgeMask,
    /// Mask signed-distance field image (K-CMP5.1 CPU only):
    /// R = signed distance of the `mask` R>0.5 edge in pixels.
    MaskToSdf,
    /// Advanced keying (K-CMP5.2 CPU only, documented subset):
    /// RMS distance matte + despill + optional garbage/core mattes.
    Keying {
        #[serde(default = "default_key_color")]
        key_color: [f32; 3],
        #[serde(default = "default_clip_black")]
        clip_black: f32,
        #[serde(default = "default_clip_white")]
        clip_white: f32,
        #[serde(default = "default_one_f32")]
        despill_strength: f32,
        #[serde(default)]
        dilate: i32,
        #[serde(default)]
        feather_radius: u32,
        #[serde(default)]
        preblur_radius: u32,
    },
    /// Keying screen matte gradient (K-CMP5.2 CPU only).
    KeyingScreen {
        #[serde(default = "default_key_color")]
        key_color: [f32; 3],
    },
    /// Legacy chroma key by color distance (K-CMP5.2 CPU only).
    ChromaKey {
        #[serde(default = "default_key_color")]
        key_color: [f32; 3],
        #[serde(default = "default_chroma_threshold")]
        threshold: f32,
        #[serde(default = "default_key_low")]
        smoothness: f32,
    },
    /// Exact-color transparent key (K-CMP5.2 CPU only).
    ColorKey {
        #[serde(default = "default_key_color")]
        key_color: [f32; 3],
        #[serde(default = "default_key_low")]
        threshold: f32,
    },
    /// Single-channel range key (K-CMP5.2 CPU only).
    ChannelKey {
        #[serde(default)]
        channel: KeyChannel,
        #[serde(default = "default_key_low")]
        low: f32,
        #[serde(default = "default_key_high")]
        high: f32,
    },
    /// Difference-of-images key (K-CMP5.2 CPU only).
    DifferenceKey {
        #[serde(default = "default_key_low")]
        low: f32,
        #[serde(default = "default_clip_white")]
        high: f32,
    },
    /// Color-distance range key (K-CMP5.2 CPU only).
    DistanceKey {
        #[serde(default = "default_key_color")]
        key_color: [f32; 3],
        #[serde(default)]
        low: f32,
        #[serde(default = "default_one_f32")]
        high: f32,
    },
    /// Luminance range key (K-CMP5.2 CPU only).
    LuminanceKey {
        #[serde(default = "default_key_low")]
        low: f32,
        #[serde(default = "default_key_high")]
        high: f32,
    },
    /// Spill suppression toward the key's non-dominant channels
    /// (K-CMP5.2 CPU only).
    ColorSpill {
        #[serde(default = "default_key_color")]
        key_color: [f32; 3],
        #[serde(default)]
        balance: f32,
        #[serde(default = "default_one_f32")]
        strength: f32,
    },
    /// Cryptomatte picking (K-CMP5.3 CPU only): matte where any rank
    /// channel (R/G/B) matches a selected name-hash or numeric id
    /// within `tolerance`. Empty selection yields an all-black matte.
    Cryptomatte {
        #[serde(default)]
        names: Vec<String>,
        #[serde(default)]
        ids: Vec<f32>,
        #[serde(default)]
        tolerance: f32,
    },
    /// Object-index mask (K-CMP5.3 CPU only): white where the R
    /// channel rounds to `index`.
    IdMask {
        #[serde(default)]
        index: u32,
    },
    /// Similarity transform about the image center (K-CMP6.1 CPU only):
    /// translate + rotate + scale, bilinear, transparent outside.
    Transform {
        #[serde(default)]
        translate_x: f32,
        #[serde(default)]
        translate_y: f32,
        #[serde(default)]
        angle_deg: f32,
        #[serde(default = "default_one_f32")]
        scale_x: f32,
        #[serde(default = "default_one_f32")]
        scale_y: f32,
    },
    /// Translation by (x, y) pixels (K-CMP6.1 CPU only).
    Translate {
        #[serde(default)]
        x: f32,
        #[serde(default)]
        y: f32,
    },
    /// Rotation about the image center (K-CMP6.1 CPU only).
    Rotate {
        #[serde(default)]
        angle_deg: f32,
    },
    /// Axis scaling about the image center (K-CMP6.1 CPU only).
    Scale {
        #[serde(default = "default_one_f32")]
        scale_x: f32,
        #[serde(default = "default_one_f32")]
        scale_y: f32,
    },
    /// Mirror flip (K-CMP6.1 CPU only).
    Flip {
        #[serde(default)]
        axis: FlipAxis,
    },
    /// Rectangular crop with transparent fill outside (K-CMP6.1 CPU only);
    /// output size is width x height, offsets may be negative.
    Crop {
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    },
    /// Corner pin (K-CMP6.2 CPU only): input corners pinned to the
    /// destination corners (pixels, TL/TR/BR/BL) via homography warp.
    CornerPin {
        top_left: [f32; 2],
        top_right: [f32; 2],
        bottom_right: [f32; 2],
        bottom_left: [f32; 2],
    },
    /// Displacement warp (K-CMP6.2 CPU only): samples the image offset
    /// by the linked `displacement` image ((v-0.5)*2*scale per axis).
    Displace {
        #[serde(default = "default_one_f32")]
        scale_x: f32,
        #[serde(default = "default_one_f32")]
        scale_y: f32,
    },
    /// Radial lens distortion (K-CMP6.2 CPU only): barrel/pincushion
    /// polynomial with per-channel dispersion, optional fit scaling
    /// and deterministic per-frame jitter center (from context frame).
    LensDistortion {
        #[serde(default)]
        distortion: f32,
        #[serde(default)]
        dispersion: f32,
        #[serde(default)]
        fit: bool,
        #[serde(default)]
        jitter: f32,
    },
    /// UV remap (K-CMP6.2 CPU only): samples `image` at the linked
    /// `uv` image coordinates (R,G in 0..=1 spans the source).
    MapUv,
    /// Blender 16-mode blend mix (K-CMP7.1 CPU only): per-channel blend
    /// of `image_b` over `image_a`, mixed by `factor`.
    BlendMix {
        #[serde(default)]
        mode: BlendMode16,
        #[serde(default = "default_one_f32")]
        factor: f32,
    },
    /// Scalar math (K-CMP7.2 CPU only): 40 Blender Math operations on
    /// linked/field Float inputs (a, b, c), optional 0..=1 clamp.
    Math {
        #[serde(default)]
        op: MathOp,
        #[serde(default = "default_mix_factor")]
        value_a: f32,
        #[serde(default = "default_mix_factor")]
        value_b: f32,
        #[serde(default)]
        value_c: f32,
        #[serde(default)]
        clamp: bool,
    },
    /// Vector math (K-CMP7.2 CPU only): output socket is `vector`
    /// (Vector) or `value` (Float) depending on the operation.
    VectorMath {
        #[serde(default)]
        op: VectorMathOp,
        #[serde(default)]
        vector_a: [f32; 3],
        #[serde(default)]
        vector_b: [f32; 3],
        #[serde(default = "default_one_f32")]
        scale: f32,
    },
    /// Map Range (K-CMP7.3 CPU only): remap `value` between ranges
    /// with Linear/Stepped/Smoothstep interpolation and optional clamp.
    MapRange {
        #[serde(default)]
        value: f32,
        #[serde(default)]
        from_min: f32,
        #[serde(default = "default_one_f32")]
        from_max: f32,
        #[serde(default)]
        to_min: f32,
        #[serde(default = "default_one_f32")]
        to_max: f32,
        #[serde(default)]
        interpolation: MapRangeInterp,
        #[serde(default = "default_true_cc")]
        clamp: bool,
        #[serde(default = "default_stepped_step")]
        stepped_step: f32,
    },
    /// Clamp (K-CMP7.3 CPU only): MinMax clamp or Range wrap.
    Clamp {
        #[serde(default)]
        clamp_type: ClampType,
        #[serde(default)]
        value: f32,
        #[serde(default)]
        min: f32,
        #[serde(default = "default_one_f32")]
        max: f32,
    },
    /// Color ramp (K-CMP7.3 CPU only): `factor` evaluated through the
    /// stop ramp (Ease/Linear/Constant/Cardinal interpolation).
    ColorRamp {
        #[serde(default)]
        stops: Vec<ColorStop>,
        #[serde(default)]
        interpolation: ColorRampInterp,
        #[serde(default)]
        factor: f32,
    },
    /// Float curve (K-CMP7.3 CPU only): `value` through the point
    /// curve (Catmull-Rom, ends clamped) to `result`.
    FloatCurve {
        #[serde(default)]
        points: Vec<[f32; 2]>,
        #[serde(default)]
        value: f32,
    },
    /// Movie-clip distortion (K-CMP6.3 CPU only): radial polynomial
    /// approximation of the clip distortion model (single-k v1).
    MovieDistortion {
        #[serde(default)]
        distortion: f32,
        #[serde(default)]
        dispersion: f32,
        #[serde(default)]
        fit: bool,
    },
    /// Plane-track deform (K-CMP6.3 CPU only): rectifies the quad
    /// spanned by `track_corners` (footage pixels TL/TR/BR/BL) into a
    /// width x height output via homography.
    PlaneTrackDeform {
        track_corners: [[f32; 2]; 4],
        width: u32,
        height: u32,
    },
    /// Manual stabilization (K-CMP6.3 CPU only): inverse similarity
    /// compensation (translation/rotation/scale) applied to the frame;
    /// per-frame auto-tracking from clip tracks is deferred
    /// (TrackPosition supplies the measured positions).
    Stabilize2D {
        #[serde(default)]
        translation_x: f32,
        #[serde(default)]
        translation_y: f32,
        #[serde(default)]
        rotation_deg: f32,
        #[serde(default = "default_one_f32")]
        scale: f32,
    },
    /// Tracked point position (K-CMP6.3): `position` Vector output
    /// interpolated linearly through (frame, x, y) keyframes at the
    /// context frame (ends clamped).
    TrackPosition {
        points: Vec<[f32; 3]>,
    },
    /// Value-noise fBm texture (K-CMP7.4 CPU only).
    NoiseTexture {
        width: u32,
        height: u32,
        #[serde(default = "default_noise_scale")]
        scale: f32,
        #[serde(default = "default_octaves_u32")]
        detail: u32,
        #[serde(default = "default_mix_factor")]
        roughness: f32,
        #[serde(default)]
        distortion: f32,
        #[serde(default)]
        seed: u32,
    },
    /// Jittered-grid Voronoi texture (K-CMP7.4 CPU only).
    VoronoiTexture {
        width: u32,
        height: u32,
        #[serde(default = "default_noise_scale")]
        scale: f32,
        #[serde(default)]
        feature: VoronoiFeature,
        #[serde(default = "default_one_f32")]
        smoothness: f32,
        #[serde(default = "default_one_f32")]
        randomness: f32,
        #[serde(default)]
        seed: u32,
    },
    /// Wave texture (K-CMP7.4 CPU only, documented simplification).
    WaveTexture {
        width: u32,
        height: u32,
        #[serde(default)]
        wave_type: WaveType,
        #[serde(default)]
        bands_direction: BandsDirection,
        #[serde(default)]
        profile: WaveProfile,
        #[serde(default = "default_noise_scale")]
        scale: f32,
        #[serde(default)]
        distortion: f32,
        #[serde(default = "default_octaves_u32")]
        detail: u32,
        #[serde(default = "default_mix_factor")]
        detail_scale: f32,
        #[serde(default)]
        phase_offset: f32,
        #[serde(default)]
        seed: u32,
    },
    /// Gabor stand-in texture (K-CMP7.4 CPU only, documented
    /// approximation: oriented sinusoid with noise phase).
    GaborTexture {
        width: u32,
        height: u32,
        #[serde(default = "default_noise_scale")]
        scale: f32,
        #[serde(default)]
        angle_deg: f32,
        #[serde(default)]
        seed: u32,
    },
    /// Brick pattern texture (K-CMP7.4 CPU only, documented subset).
    BrickTexture {
        width: u32,
        height: u32,
        #[serde(default = "default_brick_c1")]
        color1: [f32; 3],
        #[serde(default = "default_brick_c2")]
        color2: [f32; 3],
        #[serde(default = "default_mortar_c")]
        mortar_color: [f32; 3],
        #[serde(default = "default_mix_factor")]
        offset: f32,
        #[serde(default = "default_offset_freq")]
        offset_frequency: u32,
        #[serde(default = "default_one_f32")]
        squash: f32,
        #[serde(default = "default_offset_freq")]
        squash_frequency: u32,
        #[serde(default = "default_brick_width")]
        brick_width: u32,
        #[serde(default = "default_row_height")]
        row_height: u32,
        #[serde(default = "default_mortar_size")]
        mortar_size: u32,
        #[serde(default)]
        bias: f32,
        #[serde(default)]
        seed: u32,
    },
    /// Two-color checkerboard (K-CMP7.4 CPU only).
    CheckerTexture {
        width: u32,
        height: u32,
        #[serde(default = "default_checker_white")]
        color1: [f32; 3],
        #[serde(default)]
        color2: [f32; 3],
        #[serde(default = "default_cell_size")]
        cell_size: u32,
    },
    /// Coordinate gradient (K-CMP7.4 CPU only).
    GradientTexture {
        #[serde(default)]
        gradient_type: GradientType,
        width: u32,
        height: u32,
    },
    /// Magic turbulence texture (K-CMP7.4 CPU only, documented
    /// sin-turbulence approximation).
    MagicTexture {
        width: u32,
        height: u32,
        #[serde(default = "default_noise_scale")]
        scale: f32,
        #[serde(default)]
        distortion: f32,
        #[serde(default)]
        seed: u32,
    },
    /// Per-pixel hash white noise (K-CMP7.4 CPU only).
    WhiteNoise {
        width: u32,
        height: u32,
        #[serde(default)]
        seed: u32,
    },
    /// 2D Roto Mask datablock raster (K-CMP8 CPU only): evaluates the
    /// embedded datablock at the context frame into a grayscale image
    /// of the declared size.
    Mask {
        datablock: MaskDatablock,
        width: u32,
        height: u32,
    },
}

fn decls_to_sockets(decls: &[DagSocketDecl]) -> Vec<(String, SocketType)> {
    decls
        .iter()
        .map(|d| (d.name.clone(), d.socket_type))
        .collect()
}

impl DagNodeKind {
    /// Named input sockets with their types (central socket registry).
    pub fn input_sockets(&self) -> Vec<(String, SocketType)> {
        match self {
            Self::AovImageInput { .. }
            | Self::ValueInput { .. }
            | Self::ColorInput { .. }
            | Self::VectorInput { .. }
            | Self::GroupInput { .. }
            | Self::NoiseTexture { .. }
            | Self::VoronoiTexture { .. }
            | Self::WaveTexture { .. }
            | Self::GaborTexture { .. }
            | Self::BrickTexture { .. }
            | Self::CheckerTexture { .. }
            | Self::GradientTexture { .. }
            | Self::MagicTexture { .. }
            | Self::WhiteNoise { .. }
            | Self::Mask { .. } => Vec::new(),
            Self::Blur { blur_type, .. } => match blur_type {
                BlurType::Box | BlurType::FastGaussian | BlurType::Gaussian => {
                    vec![("image".to_string(), SocketType::Image)]
                }
                BlurType::Bokeh => vec![
                    ("image".to_string(), SocketType::Image),
                    ("bokeh".to_string(), SocketType::Image),
                ],
                BlurType::VariableSize => vec![
                    ("image".to_string(), SocketType::Image),
                    ("size".to_string(), SocketType::Image),
                ],
            },
            Self::ColorBalance { .. } => vec![
                ("image".to_string(), SocketType::Image),
                ("factor".to_string(), SocketType::Float),
            ],
            Self::DilateErode { .. }
            | Self::BrightContrast { .. }
            | Self::Viewer => vec![("image".to_string(), SocketType::Image)],
            Self::Mix { .. } => vec![
                ("image_a".to_string(), SocketType::Image),
                ("image_b".to_string(), SocketType::Image),
                ("factor".to_string(), SocketType::Float),
            ],
            Self::MaskMultiply => vec![
                ("image".to_string(), SocketType::Image),
                ("mask".to_string(), SocketType::Image),
            ],
            Self::GroupOutput { socket_type, .. } => {
                vec![("value".to_string(), *socket_type)]
            }
            Self::GroupInstance { template } => decls_to_sockets(&template.inputs),
            Self::RepeatZone { body, .. } => decls_to_sockets(&body.inputs),
            Self::BundleCreate { fields } => decls_to_sockets(fields),
            Self::Unbundle { .. } => vec![("bundle".to_string(), SocketType::Bundle)],
            Self::Split { .. } => vec![
                ("image_a".to_string(), SocketType::Image),
                ("image_b".to_string(), SocketType::Image),
                ("factor".to_string(), SocketType::Float),
            ],
            Self::FileOutput { slots, .. } => slots
                .iter()
                .map(|s| (s.name.clone(), SocketType::Image))
                .collect(),
            Self::RenderLayers { .. } | Self::BlankImage { .. } | Self::SceneTime => Vec::new(),
            Self::Switch { .. } => vec![
                ("image_a".to_string(), SocketType::Image),
                ("image_b".to_string(), SocketType::Image),
                ("switch".to_string(), SocketType::Float),
            ],
            Self::SwitchView => vec![
                ("left".to_string(), SocketType::Image),
                ("right".to_string(), SocketType::Image),
                ("view".to_string(), SocketType::Float),
            ],
            Self::DepthCombine { .. } => vec![
                ("image_a".to_string(), SocketType::Image),
                ("depth_a".to_string(), SocketType::Image),
                ("image_b".to_string(), SocketType::Image),
                ("depth_b".to_string(), SocketType::Image),
            ],
            Self::RelativeToPixel { .. } => vec![("vector".to_string(), SocketType::Vector)],
            Self::Image { .. } | Self::ImageCoordinates { .. } | Self::BokehImage { .. } | Self::StripInfo => Vec::new(),
            Self::ImageInfo => vec![("image".to_string(), SocketType::Image)],
            Self::TimeCurve { .. } => vec![("time".to_string(), SocketType::Float)],
            Self::BilateralBlur { .. }
            | Self::DirectionalBlur { .. }
            | Self::Convolve { .. }
            | Self::Pixelate { .. }
            | Self::Posterize { .. }
            | Self::Glare { .. } => vec![("image".to_string(), SocketType::Image)],
            Self::BokehBlur => vec![
                ("image".to_string(), SocketType::Image),
                ("bokeh".to_string(), SocketType::Image),
            ],
            Self::Defocus { .. } => vec![
                ("image".to_string(), SocketType::Image),
                ("z".to_string(), SocketType::Image),
            ],
            Self::VectorBlur { .. } => vec![
                ("image".to_string(), SocketType::Image),
                ("vector".to_string(), SocketType::Image),
            ],
            Self::AntiAliasing { .. }
            | Self::Denoise { .. }
            | Self::Despeckle
            | Self::Kuwahara { .. } => vec![("image".to_string(), SocketType::Image)],
            Self::Inpaint => vec![
                ("image".to_string(), SocketType::Image),
                ("mask".to_string(), SocketType::Image),
            ],
            Self::ColorCorrection { .. } => vec![
                ("image".to_string(), SocketType::Image),
                ("mask".to_string(), SocketType::Image),
            ],
            Self::Exposure { .. }
            | Self::Levels { .. }
            | Self::Normalize
            | Self::ToneMap { .. } => vec![("image".to_string(), SocketType::Image)],
            Self::HueCorrect { .. } | Self::Hsv { .. } => vec![
                ("image".to_string(), SocketType::Image),
                ("factor".to_string(), SocketType::Float),
            ],
            Self::RgbCurves { .. } => vec![("image".to_string(), SocketType::Image)],
            Self::AlphaConvert { .. }
            | Self::Invert
            | Self::RgbToBw
            | Self::ConvertColorSpace { .. }
            | Self::ConvertToDisplay { .. } => {
                vec![("image".to_string(), SocketType::Image)]
            }
            Self::SetAlpha => vec![
                ("image".to_string(), SocketType::Image),
                ("alpha".to_string(), SocketType::Image),
            ],
            Self::AlphaOver { .. } => vec![
                ("background".to_string(), SocketType::Image),
                ("foreground".to_string(), SocketType::Image),
                ("factor".to_string(), SocketType::Float),
            ],
            Self::SeparateColor { .. } => vec![("color".to_string(), SocketType::Color)],
            Self::CombineColor { mode, .. } => mode
                .socket_names()
                .iter()
                .map(|n| (n.to_string(), SocketType::Float))
                .collect(),
            Self::Normal => vec![
                ("x".to_string(), SocketType::Float),
                ("y".to_string(), SocketType::Float),
                ("z".to_string(), SocketType::Float),
            ],
            Self::BoxMask { .. } | Self::EllipseMask { .. } => Vec::new(),
            Self::DoubleEdgeMask => vec![
                ("inner_mask".to_string(), SocketType::Image),
                ("outer_mask".to_string(), SocketType::Image),
            ],
            Self::MaskToSdf => vec![("mask".to_string(), SocketType::Image)],
            Self::Keying { .. } => vec![
                ("image".to_string(), SocketType::Image),
                ("garbage".to_string(), SocketType::Image),
                ("core".to_string(), SocketType::Image),
            ],
            Self::KeyingScreen { .. }
            | Self::ChromaKey { .. }
            | Self::ColorKey { .. }
            | Self::ChannelKey { .. }
            | Self::DistanceKey { .. }
            | Self::LuminanceKey { .. }
            | Self::ColorSpill { .. } => vec![("image".to_string(), SocketType::Image)],
            Self::DifferenceKey { .. } => vec![
                ("image_a".to_string(), SocketType::Image),
                ("image_b".to_string(), SocketType::Image),
            ],
            Self::Cryptomatte { .. } | Self::IdMask { .. } => {
                vec![("image".to_string(), SocketType::Image)]
            }
            Self::Transform { .. }
            | Self::Translate { .. }
            | Self::Rotate { .. }
            | Self::Scale { .. }
            | Self::Flip { .. }
            | Self::Crop { .. } => vec![("image".to_string(), SocketType::Image)],
            Self::CornerPin { .. } | Self::LensDistortion { .. } => {
                vec![("image".to_string(), SocketType::Image)]
            }
            Self::Displace { .. } => vec![
                ("image".to_string(), SocketType::Image),
                ("displacement".to_string(), SocketType::Image),
            ],
            Self::MapUv => vec![
                ("image".to_string(), SocketType::Image),
                ("uv".to_string(), SocketType::Image),
            ],
            Self::MovieDistortion { .. }
            | Self::PlaneTrackDeform { .. }
            | Self::Stabilize2D { .. } => vec![("image".to_string(), SocketType::Image)],
            Self::TrackPosition { .. } => Vec::new(),
            Self::BlendMix { .. } => vec![
                ("image_a".to_string(), SocketType::Image),
                ("image_b".to_string(), SocketType::Image),
                ("factor".to_string(), SocketType::Float),
            ],
            Self::Math { .. } => vec![
                ("value_a".to_string(), SocketType::Float),
                ("value_b".to_string(), SocketType::Float),
                ("value_c".to_string(), SocketType::Float),
            ],
            Self::VectorMath { .. } => vec![
                ("vector_a".to_string(), SocketType::Vector),
                ("vector_b".to_string(), SocketType::Vector),
                ("scale".to_string(), SocketType::Float),
            ],
            Self::MapRange { .. } => vec![("value".to_string(), SocketType::Float)],
            Self::Clamp { .. } => vec![
                ("value".to_string(), SocketType::Float),
                ("min".to_string(), SocketType::Float),
                ("max".to_string(), SocketType::Float),
            ],
            Self::ColorRamp { .. } => vec![("factor".to_string(), SocketType::Float)],
            Self::FloatCurve { .. } => vec![("value".to_string(), SocketType::Float)],
            Self::Filter { .. } => vec![
                ("image".to_string(), SocketType::Image),
                ("factor".to_string(), SocketType::Float),
            ],
        }
    }

    /// Named output sockets with their types (central socket registry).
    pub fn output_sockets(&self) -> Vec<(String, SocketType)> {
        match self {
            Self::AovImageInput { .. } => vec![("image".to_string(), SocketType::Image)],
            Self::ValueInput { .. } => vec![("value".to_string(), SocketType::Float)],
            Self::ColorInput { .. } => vec![("color".to_string(), SocketType::Color)],
            Self::VectorInput { .. } => vec![("vector".to_string(), SocketType::Vector)],
            Self::GroupInput { socket_type, .. } => {
                vec![("value".to_string(), *socket_type)]
            }
            Self::GroupOutput { .. } | Self::FileOutput { .. } => Vec::new(),
            Self::RenderLayers { passes } => passes
                .iter()
                .map(|p| (p.clone(), SocketType::Image))
                .collect(),
            Self::BlankImage { .. }
            | Self::Switch { .. }
            | Self::SwitchView
            | Self::DepthCombine { .. } => vec![("image".to_string(), SocketType::Image)],
            Self::SceneTime => vec![
                ("frame".to_string(), SocketType::Float),
                ("seconds".to_string(), SocketType::Float),
            ],
            Self::RelativeToPixel { .. } => vec![("vector".to_string(), SocketType::Vector)],
            Self::Image { .. }
            | Self::ImageCoordinates { .. }
            | Self::BokehImage { .. } => vec![("image".to_string(), SocketType::Image)],
            Self::ImageInfo => vec![
                ("width".to_string(), SocketType::Float),
                ("height".to_string(), SocketType::Float),
            ],
            Self::TimeCurve { .. } => vec![("value".to_string(), SocketType::Float)],
            Self::StripInfo => vec![
                ("start_frame".to_string(), SocketType::Float),
                ("end_frame".to_string(), SocketType::Float),
                ("duration".to_string(), SocketType::Float),
                ("channel".to_string(), SocketType::Float),
            ],
            Self::BilateralBlur { .. }
            | Self::DirectionalBlur { .. }
            | Self::Filter { .. }
            | Self::Convolve { .. }
            | Self::Pixelate { .. }
            | Self::Posterize { .. }
            | Self::Glare { .. }
            | Self::BokehBlur
            | Self::Defocus { .. }
            | Self::VectorBlur { .. }
            | Self::AntiAliasing { .. }
            | Self::Denoise { .. }
            | Self::Despeckle
            | Self::Inpaint
            | Self::Kuwahara { .. }
            | Self::ColorCorrection { .. }
            | Self::Exposure { .. }
            | Self::Normalize
            | Self::ToneMap { .. }
            | Self::HueCorrect { .. }
            | Self::Hsv { .. }
            | Self::RgbCurves { .. }
            | Self::AlphaConvert { .. }
            | Self::AlphaOver { .. }
            | Self::SetAlpha
            | Self::Invert
            | Self::RgbToBw
            | Self::ConvertColorSpace { .. }
            | Self::ConvertToDisplay { .. } => vec![("image".to_string(), SocketType::Image)],
            Self::CombineColor { .. } | Self::Normal => {
                vec![("color".to_string(), SocketType::Color)]
            }
            Self::SeparateColor { mode } => mode
                .socket_names()
                .iter()
                .map(|n| (n.to_string(), SocketType::Float))
                .collect(),
            Self::Levels { .. } => vec![
                ("mean".to_string(), SocketType::Float),
                ("standard_deviation".to_string(), SocketType::Float),
                ("minimum".to_string(), SocketType::Float),
                ("maximum".to_string(), SocketType::Float),
            ],
            Self::BoxMask { .. }
            | Self::EllipseMask { .. }
            | Self::DoubleEdgeMask
            | Self::MaskToSdf
            | Self::Keying { .. }
            | Self::KeyingScreen { .. }
            | Self::ChromaKey { .. }
            | Self::ColorKey { .. }
            | Self::ChannelKey { .. }
            | Self::DifferenceKey { .. }
            | Self::DistanceKey { .. }
            | Self::LuminanceKey { .. }
            | Self::ColorSpill { .. }
            | Self::Cryptomatte { .. }
            | Self::IdMask { .. }
            | Self::Transform { .. }
            | Self::Translate { .. }
            | Self::Rotate { .. }
            | Self::Scale { .. }
            | Self::Flip { .. }
            | Self::Crop { .. }
            | Self::CornerPin { .. }
            | Self::Displace { .. }
            | Self::LensDistortion { .. }
            | Self::MapUv
            | Self::BlendMix { .. }
            | Self::MovieDistortion { .. }
            | Self::PlaneTrackDeform { .. }
            | Self::Stabilize2D { .. } => vec![("image".to_string(), SocketType::Image)],
            Self::NoiseTexture { .. }
            | Self::VoronoiTexture { .. }
            | Self::WaveTexture { .. }
            | Self::GaborTexture { .. }
            | Self::BrickTexture { .. }
            | Self::CheckerTexture { .. }
            | Self::GradientTexture { .. }
            | Self::MagicTexture { .. }
            | Self::WhiteNoise { .. }
            | Self::Mask { .. } => vec![("image".to_string(), SocketType::Image)],
            Self::TrackPosition { .. } => vec![("position".to_string(), SocketType::Vector)],
            Self::MapRange { .. } | Self::Clamp { .. } | Self::FloatCurve { .. } => {
                vec![("result".to_string(), SocketType::Float)]
            }
            Self::ColorRamp { .. } => vec![("color".to_string(), SocketType::Color)],
            Self::Math { .. } => vec![("value".to_string(), SocketType::Float)],
            Self::VectorMath { op, .. } => {
                if op.is_float_output() {
                    vec![("value".to_string(), SocketType::Float)]
                } else {
                    vec![("vector".to_string(), SocketType::Vector)]
                }
            }
            Self::GroupInstance { template } => decls_to_sockets(&template.outputs),
            Self::RepeatZone { body, .. } => decls_to_sockets(&body.outputs),
            Self::Blur { .. }
            | Self::DilateErode { .. }
            | Self::ColorBalance { .. }
            | Self::BrightContrast { .. }
            | Self::Mix { .. }
            | Self::MaskMultiply
            | Self::Viewer
            | Self::Split { .. } => vec![("image".to_string(), SocketType::Image)],
            Self::BundleCreate { .. } => vec![("bundle".to_string(), SocketType::Bundle)],
            Self::Unbundle { fields } => decls_to_sockets(fields),
        }
    }
}

/// One DAG node instance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DagNode {
    pub id: String,
    pub kind: DagNodeKind,
}

/// One typed link from an output socket to an input socket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DagLink {
    pub from_node: String,
    pub from_socket: String,
    pub to_node: String,
    pub to_socket: String,
}

/// Free-form compositor DAG (nodes + links), evaluated over named AOV inputs.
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

/// Loads an image file for the `Image` node (K-CMP2.2): `.exr` via the
/// `exr` crate (first layer, R/G/B/A channels, missing alpha = 1),
/// everything else via the `image` crate (png/jpeg features). Path
/// resolution and workspace isolation are the caller's duty (Studio
/// bridge / LLM tool layer); this helper only opens the given path.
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

/// Named render-pass name for a legacy `AovChannel` (K-CMP2.1 plumbing:
/// the context passes map is keyed by these names).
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

/// Named evaluation context (K-CMP2.1): frame/time scalars for time
/// nodes plus the named pass map consumed by `RenderLayers` and the
/// legacy AOV inputs. Production pass extraction from renderer frames
/// (66-pass Render Layers parity across renderers) is recorded as a
/// deviation in the parity report; the map itself is the contract.
#[derive(Debug, Clone, Default)]
pub struct DagEvalContext {
    /// Current frame number (Scene Time `frame` output).
    pub frame: i64,
    /// Current scene time in seconds (Scene Time `seconds` output).
    pub time_s: f32,
    /// Named passes keyed by pass name (`"Combined"`, `"Depth"`, ...).
    pub passes: BTreeMap<String, FloatImage>,
    /// VSE strip metadata for `StripInfo` when the DAG runs inside the
    /// sequencer (K-CMP2.2/K-CMP9); `None` outside VSE.
    pub strip: Option<StripInfoData>,
}

/// Strip metadata exposed by the `StripInfo` node (K-CMP2.2 scalar subset:
/// channel + frame range; name/aspect outputs deferred with K-CMP9/10).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StripInfoData {
    pub channel: i32,
    pub start_frame: i64,
    pub end_frame: i64,
}

impl DagEvalContext {
    /// Wraps the legacy AOV input map as named passes (frame/time zero).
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

/// Evaluation backend for image kernels (K-CMP1.3). Structural kinds
/// (sources, groups, repeat, bundles, split, file output) always run on
/// the CPU orchestrator; `Gpu` routes only the six image ops through
/// `render-gpu`'s compute evaluator and errors (no silent fallback)
/// when no adapter is available.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DagEvalBackend {
    #[default]
    Cpu,
    Gpu,
}

/// Viewport presentation mode for the DAG (K-CMP1.4, mirroring Blender's
/// Viewport Compositor visibility): `Disabled` skips the DAG in previews,
/// `Camera` applies it for camera views, `Always` applies unconditionally.
/// Final video export always composites regardless of this mode; until a
/// non-camera preview path exists, `Camera` and `Always` behave alike in
/// the wired preview paths.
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

/// Blends RGB of `base` toward `core` by `f` (alpha from `base`).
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

/// Binary geometric mask (K-CMP5.1): axis-aligned or rotated box /
/// ellipse centered at fraction (x, y) of the declared image size
/// (y measured from the top row, consistent with `ImageCoordinates`).
/// White (1) inside, black (0) outside, alpha 1.
#[allow(clippy::too_many_arguments)]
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

/// Maximum group/repeat nesting depth accepted by the evaluator.
const MAX_NESTING_DEPTH: usize = 32;

impl CompositorDag {
    fn node_by_id<'a>(&'a self, id: &str) -> Option<&'a DagNode> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// Validates ids, link endpoints, socket existence/types, single-driver
    /// inputs, acyclicity, and (recursively) embedded template interfaces.
    /// All errors carry the `[CHECK]` prefix.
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

    /// Deterministic topological evaluation order (Kahn's algorithm over a
    /// sorted ready set). Errors with `[CHECK]` on cycles or unknown link
    /// endpoints; call [`Self::validate`] first for full diagnostics.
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

    /// Evaluates every node in topological order. Returns evaluated outputs
    /// keyed by `"{node_id}.{socket}"`. Image kernels delegate to
    /// `nodes::apply_node`; dimension mismatches surface as its `[CHECK]`
    /// errors.
    pub fn evaluate(
        &self,
        inputs: &BTreeMap<AovChannel, FloatImage>,
    ) -> Result<BTreeMap<String, DagValue>, String> {
        self.evaluate_with_backend(inputs, DagEvalBackend::Cpu)
    }

    /// Evaluates with an explicit image-kernel backend (K-CMP1.3).
    /// `Gpu` errors with `[CHECK]` when no adapter is available.
    pub fn evaluate_with_backend(
        &self,
        inputs: &BTreeMap<AovChannel, FloatImage>,
        backend: DagEvalBackend,
    ) -> Result<BTreeMap<String, DagValue>, String> {
        let ctx = DagEvalContext::from_aov_inputs(inputs);
        self.evaluate_ctx(&ctx, backend)
    }

    /// Primary evaluation entry point (K-CMP2.1): named passes plus
    /// frame/time scalars from `ctx`.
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
                            // Single numeric source: reuse the linear mix
                            // kernel with the second input staged under a
                            // scratch AOV key.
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
                    let value = if t <= sorted[0][0] {
                        sorted[0][1]
                    } else if t >= sorted.last().unwrap()[0] {
                        sorted.last().unwrap()[1]
                    } else {
                        let mut v = sorted.last().unwrap()[1];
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
                DagNodeKind::Levels { channel } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' levels not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let (mean, std_dev, min, max) = levels_stats(&img, *channel);
                    vec![
                        ("mean".to_string(), DagValue::Float(mean)),
                        (
                            "standard_deviation".to_string(),
                            DagValue::Float(std_dev),
                        ),
                        ("minimum".to_string(), DagValue::Float(min)),
                        ("maximum".to_string(), DagValue::Float(max)),
                    ]
                }
                DagNodeKind::Normalize => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' normalize not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = normalize_image(&img);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::ToneMap {
                    tone_type,
                    key,
                    balance,
                    gamma,
                    intensity,
                    contrast,
                    light_adaptation,
                    chromatic_adaptation,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' tone map not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = match tone_type {
                        ToneMapType::RhSimple => tone_map_simple(&img, *key, *balance, *gamma)?,
                        ToneMapType::Photoreceptor => tone_map_photoreceptor(
                            &img,
                            *intensity,
                            *contrast,
                            *light_adaptation,
                            *chromatic_adaptation,
                        )?,
                    };
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::HueCorrect {
                    hue_curve,
                    saturation_curve,
                    value_curve,
                    factor,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' hue correct not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let f = resolve_factor(&values, &node.id, *factor)?;
                    let out = hue_correct_image(
                        &img,
                        hue_curve,
                        saturation_curve,
                        value_curve,
                        f,
                    )?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Hsv {
                    hue,
                    saturation,
                    value,
                    factor,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' hsv not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let f = resolve_factor(&values, &node.id, *factor)?;
                    let out = hsv_adjust_image(&img, *hue, *saturation, *value, f)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::RgbCurves {
                    master,
                    red,
                    green,
                    blue,
                    black_level,
                    white_level,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' rgb curves not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = rgb_curves_image(
                        &img,
                        master,
                        red,
                        green,
                        blue,
                        *black_level,
                        *white_level,
                    )?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::AlphaConvert { premultiply } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' alpha convert not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = alpha_convert_image(&img, *premultiply);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::AlphaOver { mode, factor } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' alpha over not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let bg = resolve_image(&values, &node.id, "background")?;
                    let fg = resolve_image(&values, &node.id, "foreground")?;
                    let f = resolve_factor(&values, &node.id, *factor)?;
                    let out = alpha_over_image(&bg, &fg, *mode, f)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::SetAlpha => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' set alpha not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let alpha = resolve_image(&values, &node.id, "alpha")?;
                    let out = set_alpha_image(&img, &alpha)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Invert => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' invert not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = invert_image(&img);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::RgbToBw => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' rgb-to-bw not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = rgb_to_bw_image(&img);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::CombineColor { mode, values: defaults } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' combine color not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let mut vals = *defaults;
                    for (i, name) in mode.socket_names().iter().enumerate() {
                        if incoming.contains_key(&(node.id.clone(), (*name).to_string())) {
                            match resolve(&values, &node.id, name)? {
                                DagValue::Float(v) => vals[i] = v,
                                other => {
                                    return Err(format!(
                                        "[CHECK] Compositor DAG node '{}' input '{name}' expected float, got {}",
                                        node.id,
                                        other.socket_type().name()
                                    ))
                                }
                            }
                        }
                    }
                    let color = combine_color_value(*mode, vals)?;
                    vec![("color".to_string(), DagValue::Color(color))]
                }
                DagNodeKind::SeparateColor { mode } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' separate color not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let color = match resolve(&values, &node.id, "color")? {
                        DagValue::Color(c) => c,
                        other => {
                            return Err(format!(
                                "[CHECK] Compositor DAG node '{}' input 'color' expected color, got {}",
                                node.id,
                                other.socket_type().name()
                            ))
                        }
                    };
                    let comps = separate_color_value(*mode, color)?;
                    vec![
                        ("r".to_string(), DagValue::Float(comps[0])),
                        ("g".to_string(), DagValue::Float(comps[1])),
                        ("b".to_string(), DagValue::Float(comps[2])),
                        ("a".to_string(), DagValue::Float(comps[3])),
                    ]
                    .into_iter()
                    .zip(mode.socket_names().iter())
                    .map(|((_, v), name)| (name.to_string(), v))
                    .collect()
                }
                DagNodeKind::ConvertColorSpace {
                    from,
                    to,
                    config_yaml,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' convert color space not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let config = if config_yaml.trim().is_empty() {
                        render_cpu::cpu::post::ocio::OcioConfig::default_config()
                    } else {
                        render_cpu::cpu::post::ocio::parse_ocio_config(config_yaml)
                            .map_err(|e| format!("[CHECK] Compositor DAG node '{}' OCIO config parse failed: {e}", node.id))?
                    };
                    let mut out = img.data.clone();
                    for px in out.chunks_exact_mut(4) {
                        let converted = config
                            .convert([px[0] as f64, px[1] as f64, px[2] as f64], from, to)
                            .map_err(|e| format!("[CHECK] Compositor DAG node '{}' OCIO convert failed: {e}", node.id))?;
                        px[0] = converted[0] as f32;
                        px[1] = converted[1] as f32;
                        px[2] = converted[2] as f32;
                    }
                    vec![(
                        "image".to_string(),
                        DagValue::Image(FloatImage {
                            width: img.width,
                            height: img.height,
                            data: out,
                        }),
                    )]
                }
                DagNodeKind::ConvertToDisplay { view, display } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' convert to display not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let settings = render_cpu::cpu::post::ocio::OcioSettings {
                        display: display.clone(),
                        view: render_cpu::cpu::post::ocio::ViewTransform::from_name(view)
                            .map_err(|e| format!("[CHECK] Compositor DAG node '{}' display view failed: {e}", node.id))?,
                        ..Default::default()
                    };
                    let mut out = img.data.clone();
                    for px in out.chunks_exact_mut(4) {
                        let converted = render_cpu::cpu::post::ocio::apply_display_transform(
                            [px[0] as f64, px[1] as f64, px[2] as f64],
                            &settings,
                        )
                        .map_err(|e| format!("[CHECK] Compositor DAG node '{}' display transform failed: {e}", node.id))?;
                        px[0] = converted[0] as f32;
                        px[1] = converted[1] as f32;
                        px[2] = converted[2] as f32;
                    }
                    vec![(
                        "image".to_string(),
                        DagValue::Image(FloatImage {
                            width: img.width,
                            height: img.height,
                            data: out,
                        }),
                    )]
                }
                DagNodeKind::Normal => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' normal not implemented on GPU backend (K-CMP4 CPU)",
                            node.id
                        ));
                    }
                    let mut xyz = [0.0f32; 3];
                    for (i, name) in ["x", "y", "z"].iter().enumerate() {
                        match resolve(&values, &node.id, name)? {
                            DagValue::Float(v) => xyz[i] = v,
                            other => {
                                return Err(format!(
                                    "[CHECK] Compositor DAG node '{}' input '{name}' expected float, got {}",
                                    node.id,
                                    other.socket_type().name()
                                ))
                            }
                        }
                    }
                    ensure_finite(&node.id, "normal", &xyz)?;
                    vec![(
                        "color".to_string(),
                        DagValue::Color([xyz[0], xyz[1], xyz[2], 1.0]),
                    )]
                }
                DagNodeKind::BoxMask {
                    width,
                    height,
                    x,
                    y,
                    rotation_deg,
                    image_width,
                    image_height,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' box mask not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let out = geometric_mask(
                        &node.id,
                        false,
                        *width,
                        *height,
                        *x,
                        *y,
                        *rotation_deg,
                        *image_width,
                        *image_height,
                    )?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::EllipseMask {
                    width,
                    height,
                    x,
                    y,
                    rotation_deg,
                    image_width,
                    image_height,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' ellipse mask not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let out = geometric_mask(
                        &node.id,
                        true,
                        *width,
                        *height,
                        *x,
                        *y,
                        *rotation_deg,
                        *image_width,
                        *image_height,
                    )?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::DoubleEdgeMask => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' double edge mask not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let inner = resolve_image(&values, &node.id, "inner_mask")?;
                    let outer = resolve_image(&values, &node.id, "outer_mask")?;
                    if inner.width != outer.width || inner.height != outer.height {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' double edge mask dimensions differ ({}x{} vs {}x{})",
                            node.id, inner.width, inner.height, outer.width, outer.height
                        ));
                    }
                    let mut data = vec![0.0f32; inner.data.len()];
                    for i in (0..data.len()).step_by(4) {
                        let v = (outer.data[i] - inner.data[i]).clamp(0.0, 1.0);
                        data[i] = v;
                        data[i + 1] = v;
                        data[i + 2] = v;
                        data[i + 3] = 1.0;
                    }
                    vec![(
                        "image".to_string(),
                        DagValue::Image(FloatImage {
                            width: inner.width,
                            height: inner.height,
                            data,
                        }),
                    )]
                }
                DagNodeKind::MaskToSdf => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' mask to sdf not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let mask = resolve_image(&values, &node.id, "mask")?;
                    let out = super::algos::mask_to_sdf_image(&mask);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Keying {
                    key_color,
                    clip_black,
                    clip_white,
                    despill_strength,
                    dilate,
                    feather_radius,
                    preblur_radius,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' keying not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let garbage = if incoming.contains_key(&(node.id.clone(), "garbage".to_string())) {
                        Some(resolve_image(&values, &node.id, "garbage")?)
                    } else {
                        None
                    };
                    let core = if incoming.contains_key(&(node.id.clone(), "core".to_string())) {
                        Some(resolve_image(&values, &node.id, "core")?)
                    } else {
                        None
                    };
                    let out = keying_image(
                        &img,
                        *key_color,
                        *clip_black,
                        *clip_white,
                        *despill_strength,
                        *dilate,
                        *feather_radius,
                        *preblur_radius,
                        garbage.as_ref(),
                        core.as_ref(),
                    )?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::KeyingScreen { key_color } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' keying screen not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = keying_screen_image(&img, *key_color)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::ChromaKey {
                    key_color,
                    threshold,
                    smoothness,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' chroma key not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = chroma_key_image(&img, *key_color, *threshold, *smoothness)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::ColorKey {
                    key_color,
                    threshold,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' color key not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = color_key_image(&img, *key_color, *threshold)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::ChannelKey {
                    channel,
                    low,
                    high,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' channel key not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = channel_key_image(&img, *channel, *low, *high)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::DifferenceKey { low, high } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' difference key not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let a = resolve_image(&values, &node.id, "image_a")?;
                    let b = resolve_image(&values, &node.id, "image_b")?;
                    let out = difference_key_image(&a, &b, *low, *high)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::DistanceKey {
                    key_color,
                    low,
                    high,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' distance key not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = distance_key_image(&img, *key_color, *low, *high)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::LuminanceKey { low, high } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' luminance key not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = luminance_key_image(&img, *low, *high)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::ColorSpill {
                    key_color,
                    balance,
                    strength,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' color spill not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = color_spill_image(&img, *key_color, *balance, *strength)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Cryptomatte {
                    names,
                    ids,
                    tolerance,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' cryptomatte not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let mut all_ids: Vec<f32> = ids.clone();
                    for name in names {
                        all_ids.push(cryptomatte_name_to_float(name));
                    }
                    let out = cryptomatte_matte(&img, &all_ids, *tolerance)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::IdMask { index } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' id mask not implemented on GPU backend (K-CMP5 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = id_mask_image(&img, *index);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Transform {
                    translate_x,
                    translate_y,
                    angle_deg,
                    scale_x,
                    scale_y,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' transform not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = transform_image(
                        &img,
                        *translate_x,
                        *translate_y,
                        *angle_deg,
                        *scale_x,
                        *scale_y,
                    )?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Translate { x, y } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' translate not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = transform_image(&img, *x, *y, 0.0, 1.0, 1.0)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Rotate { angle_deg } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' rotate not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = transform_image(&img, 0.0, 0.0, *angle_deg, 1.0, 1.0)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Scale { scale_x, scale_y } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' scale not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = transform_image(&img, 0.0, 0.0, 0.0, *scale_x, *scale_y)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Flip { axis } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' flip not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = flip_image(&img, *axis);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Crop {
                    x,
                    y,
                    width,
                    height,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' crop not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    if *width == 0 || *height == 0 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' crop dimensions must be non-zero",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = crop_image(&img, *x, *y, *width, *height);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::CornerPin {
                    top_left,
                    top_right,
                    bottom_right,
                    bottom_left,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' corner pin not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let src = [
                        [0.0, 0.0],
                        [img.width as f32 - 1.0, 0.0],
                        [img.width as f32 - 1.0, img.height as f32 - 1.0],
                        [0.0, img.height as f32 - 1.0],
                    ];
                    let dst = [*top_left, *top_right, *bottom_right, *bottom_left];
                    let out = homography_warp(&img, src, dst)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Displace { scale_x, scale_y } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' displace not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let disp = resolve_image(&values, &node.id, "displacement")?;
                    let out = displace_image(&img, &disp, *scale_x, *scale_y)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::LensDistortion {
                    distortion,
                    dispersion,
                    fit,
                    jitter,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' lens distortion not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let center_offset = if *jitter != 0.0 {
                        if !jitter.is_finite() {
                            return Err(format!(
                                "[CHECK] Compositor DAG node '{}' lens jitter must be finite",
                                node.id
                            ));
                        }
                        let h = (ctx.frame as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                        let fx = ((h >> 40) & 0xffffff) as f32 / 0xffffff as f32;
                        let fy = ((h >> 16) & 0xffffff) as f32 / 0xffffff as f32;
                        [(fx - 0.5) * 2.0 * *jitter, (fy - 0.5) * 2.0 * *jitter]
                    } else {
                        [0.0, 0.0]
                    };
                    let out =
                        lens_distortion_image(&img, *distortion, *dispersion, *fit, center_offset)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::MapUv => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' map uv not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let uv = resolve_image(&values, &node.id, "uv")?;
                    let out = map_uv_image(&img, &uv);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::MovieDistortion {
                    distortion,
                    dispersion,
                    fit,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' movie distortion not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = lens_distortion_image(&img, *distortion, *dispersion, *fit, [0.0, 0.0])?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::PlaneTrackDeform {
                    track_corners,
                    width,
                    height,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' plane track deform not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let dst = [
                        [0.0, 0.0],
                        [*width as f32 - 1.0, 0.0],
                        [*width as f32 - 1.0, *height as f32 - 1.0],
                        [0.0, *height as f32 - 1.0],
                    ];
                    let out = homography_warp_to(&img, *track_corners, dst, *width, *height)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Stabilize2D {
                    translation_x,
                    translation_y,
                    rotation_deg,
                    scale,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' stabilize 2d not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = transform_image(
                        &img,
                        *translation_x,
                        *translation_y,
                        *rotation_deg,
                        *scale,
                        *scale,
                    )?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::TrackPosition { points } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' track position not implemented on GPU backend (K-CMP6 CPU)",
                            node.id
                        ));
                    }
                    if points.is_empty() {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' track position needs at least one keyframe",
                            node.id
                        ));
                    }
                    for p in points {
                        ensure_finite(&node.id, "track point", p)?;
                    }
                    let mut sorted: Vec<[f32; 3]> = points.clone();
                    sorted.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap_or(std::cmp::Ordering::Equal));
                    let frame = ctx.frame as f32;
                    let pos = if frame <= sorted[0][0] {
                        [sorted[0][1], sorted[0][2], 0.0]
                    } else if frame >= sorted.last().unwrap()[0] {
                        let last = sorted.last().unwrap();
                        [last[1], last[2], 0.0]
                    } else {
                        let mut p = [0.0f32; 3];
                        for w in sorted.windows(2) {
                            if frame >= w[0][0] && frame <= w[1][0] {
                                let span = w[1][0] - w[0][0];
                                let f = if span > 0.0 { (frame - w[0][0]) / span } else { 0.0 };
                                p = [
                                    w[0][1] + (w[1][1] - w[0][1]) * f,
                                    w[0][2] + (w[1][2] - w[0][2]) * f,
                                    0.0,
                                ];
                                break;
                            }
                        }
                        p
                    };
                    vec![("position".to_string(), DagValue::Vector(pos))]
                }
                DagNodeKind::BlendMix { mode, factor } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' blend mix not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    let a = resolve_image(&values, &node.id, "image_a")?;
                    let b = resolve_image(&values, &node.id, "image_b")?;
                    let f = resolve_factor(&values, &node.id, *factor)?;
                    let out = blend_mix_image(&a, &b, *mode, f)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Math {
                    op,
                    value_a,
                    value_b,
                    value_c,
                    clamp,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' math not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    let resolve_f = |socket: &str, default: f32| -> Result<f32, String> {
                        if incoming.contains_key(&(node.id.clone(), socket.to_string())) {
                            match resolve(&values, &node.id, socket)? {
                                DagValue::Float(v) => Ok(v),
                                other => Err(format!(
                                    "[CHECK] Compositor DAG node '{}' input '{socket}' expected float, got {}",
                                    node.id,
                                    other.socket_type().name()
                                )),
                            }
                        } else {
                            Ok(default)
                        }
                    };
                    let a = resolve_f("value_a", *value_a)?;
                    let b = resolve_f("value_b", *value_b)?;
                    let c = resolve_f("value_c", *value_c)?;
                    let v = eval_math(*op, a, b, c, *clamp);
                    vec![("value".to_string(), DagValue::Float(v))]
                }
                DagNodeKind::VectorMath {
                    op,
                    vector_a,
                    vector_b,
                    scale,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' vector math not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    let resolve_v = |socket: &str, default: [f32; 3]| -> Result<[f32; 3], String> {
                        if incoming.contains_key(&(node.id.clone(), socket.to_string())) {
                            match resolve(&values, &node.id, socket)? {
                                DagValue::Vector(v) => Ok(v),
                                other => Err(format!(
                                    "[CHECK] Compositor DAG node '{}' input '{socket}' expected vector, got {}",
                                    node.id,
                                    other.socket_type().name()
                                )),
                            }
                        } else {
                            Ok(default)
                        }
                    };
                    let va = resolve_v("vector_a", *vector_a)?;
                    let vb = resolve_v("vector_b", *vector_b)?;
                    let s = if incoming.contains_key(&(node.id.clone(), "scale".to_string())) {
                        match resolve(&values, &node.id, "scale")? {
                            DagValue::Float(v) => v,
                            other => {
                                return Err(format!(
                                    "[CHECK] Compositor DAG node '{}' input 'scale' expected float, got {}",
                                    node.id,
                                    other.socket_type().name()
                                ))
                            }
                        }
                    } else {
                        *scale
                    };
                    match eval_vector_math(*op, va, vb, s) {
                        VectorMathResult::Vector(v) => {
                            ensure_finite(&node.id, "vector math", &v)?;
                            vec![("vector".to_string(), DagValue::Vector(v))]
                        }
                        VectorMathResult::Float(v) => {
                            vec![("value".to_string(), DagValue::Float(v))]
                        }
                    }
                }
                DagNodeKind::MapRange {
                    value,
                    from_min,
                    from_max,
                    to_min,
                    to_max,
                    interpolation,
                    clamp,
                    stepped_step,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' map range not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    let v = if incoming.contains_key(&(node.id.clone(), "value".to_string())) {
                        match resolve(&values, &node.id, "value")? {
                            DagValue::Float(v) => v,
                            other => {
                                return Err(format!(
                                    "[CHECK] Compositor DAG node '{}' input 'value' expected float, got {}",
                                    node.id,
                                    other.socket_type().name()
                                ))
                            }
                        }
                    } else {
                        *value
                    };
                    let result = map_range(
                        v,
                        *from_min,
                        *from_max,
                        *to_min,
                        *to_max,
                        *interpolation,
                        *clamp,
                        *stepped_step,
                    )?;
                    vec![("result".to_string(), DagValue::Float(result))]
                }
                DagNodeKind::Clamp {
                    clamp_type,
                    value,
                    min,
                    max,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' clamp not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    let resolve_f = |socket: &str, default: f32| -> Result<f32, String> {
                        if incoming.contains_key(&(node.id.clone(), socket.to_string())) {
                            match resolve(&values, &node.id, socket)? {
                                DagValue::Float(v) => Ok(v),
                                other => Err(format!(
                                    "[CHECK] Compositor DAG node '{}' input '{socket}' expected float, got {}",
                                    node.id,
                                    other.socket_type().name()
                                )),
                            }
                        } else {
                            Ok(default)
                        }
                    };
                    let v = resolve_f("value", *value)?;
                    let lo = resolve_f("min", *min)?;
                    let hi = resolve_f("max", *max)?;
                    let result = clamp_value(v, lo, hi, *clamp_type)?;
                    vec![("result".to_string(), DagValue::Float(result))]
                }
                DagNodeKind::ColorRamp {
                    stops,
                    interpolation,
                    factor,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' color ramp not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    let f = resolve_factor(&values, &node.id, *factor)?;
                    let color = eval_color_ramp(stops, *interpolation, f)?;
                    vec![("color".to_string(), DagValue::Color(color))]
                }
                DagNodeKind::FloatCurve { points, value } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' float curve not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    let v = if incoming.contains_key(&(node.id.clone(), "value".to_string())) {
                        match resolve(&values, &node.id, "value")? {
                            DagValue::Float(v) => v,
                            other => {
                                return Err(format!(
                                    "[CHECK] Compositor DAG node '{}' input 'value' expected float, got {}",
                                    node.id,
                                    other.socket_type().name()
                                ))
                            }
                        }
                    } else {
                        *value
                    };
                    let result = super::algos::eval_curve(points, v)?;
                    vec![("result".to_string(), DagValue::Float(result))]
                }
                DagNodeKind::NoiseTexture {
                    width,
                    height,
                    scale,
                    detail,
                    roughness,
                    distortion,
                    seed,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' noise texture not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    if *width == 0 || *height == 0 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' texture dimensions must be non-zero",
                            node.id
                        ));
                    }
                    let out = noise_texture_image(
                        *width, *height, *scale, *detail, *roughness, *distortion, *seed,
                    );
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::VoronoiTexture {
                    width,
                    height,
                    scale,
                    feature,
                    smoothness,
                    randomness,
                    seed,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' voronoi texture not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    if *width == 0 || *height == 0 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' texture dimensions must be non-zero",
                            node.id
                        ));
                    }
                    let out = voronoi_texture_image(
                        *width, *height, *scale, *feature, *smoothness, *randomness, *seed,
                    );
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::WaveTexture {
                    width,
                    height,
                    wave_type,
                    bands_direction,
                    profile,
                    scale,
                    distortion,
                    detail,
                    detail_scale,
                    phase_offset,
                    seed,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' wave texture not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    if *width == 0 || *height == 0 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' texture dimensions must be non-zero",
                            node.id
                        ));
                    }
                    let out = wave_texture_image(
                        *width,
                        *height,
                        *wave_type,
                        *bands_direction,
                        *profile,
                        *scale,
                        *distortion,
                        *detail,
                        *detail_scale,
                        *phase_offset,
                        *seed,
                    );
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::GaborTexture {
                    width,
                    height,
                    scale,
                    angle_deg,
                    seed,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' gabor texture not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    if *width == 0 || *height == 0 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' texture dimensions must be non-zero",
                            node.id
                        ));
                    }
                    let out = gabor_texture_image(*width, *height, *scale, *angle_deg, *seed);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::BrickTexture {
                    width,
                    height,
                    color1,
                    color2,
                    mortar_color,
                    offset,
                    offset_frequency,
                    squash,
                    squash_frequency,
                    brick_width,
                    row_height,
                    mortar_size,
                    bias,
                    seed,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' brick texture not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    if *width == 0 || *height == 0 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' texture dimensions must be non-zero",
                            node.id
                        ));
                    }
                    let out = brick_texture_image(
                        *width,
                        *height,
                        *color1,
                        *color2,
                        *mortar_color,
                        *offset,
                        *offset_frequency,
                        *squash,
                        *squash_frequency,
                        *brick_width,
                        *row_height,
                        *mortar_size,
                        *bias,
                        *seed,
                    );
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::CheckerTexture {
                    width,
                    height,
                    color1,
                    color2,
                    cell_size,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' checker texture not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    if *width == 0 || *height == 0 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' texture dimensions must be non-zero",
                            node.id
                        ));
                    }
                    let out = checker_texture_image(*width, *height, *color1, *color2, *cell_size);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::GradientTexture {
                    gradient_type,
                    width,
                    height,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' gradient texture not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    if *width == 0 || *height == 0 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' texture dimensions must be non-zero",
                            node.id
                        ));
                    }
                    let out = gradient_texture_image(*width, *height, *gradient_type);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::MagicTexture {
                    width,
                    height,
                    scale,
                    distortion,
                    seed,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' magic texture not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    if *width == 0 || *height == 0 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' texture dimensions must be non-zero",
                            node.id
                        ));
                    }
                    let out = magic_texture_image(*width, *height, *scale, *distortion, *seed);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::WhiteNoise { width, height, seed } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' white noise not implemented on GPU backend (K-CMP7 CPU)",
                            node.id
                        ));
                    }
                    if *width == 0 || *height == 0 {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' texture dimensions must be non-zero",
                            node.id
                        ));
                    }
                    let out = white_noise_image(*width, *height, *seed);
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::Mask {
                    datablock,
                    width,
                    height,
                } => {
                    if backend == DagEvalBackend::Gpu {
                        return Err(format!(
                            "[CHECK] Compositor DAG node '{}' mask not implemented on GPU backend (K-CMP8 CPU)",
                            node.id
                        ));
                    }
                    let out = rasterize_mask(datablock, ctx.frame as f64, *width, *height)?;
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::FileOutput { slots, exr_path } => {
                    let mut resolved: BTreeMap<String, FloatImage> = BTreeMap::new();
                    for slot in slots {
                        resolved.insert(
                            slot.name.clone(),
                            resolve_image(&values, &node.id, &slot.name)?,
                        );
                    }
                    write_file_outputs(&node.id, slots, exr_path.as_deref(), &resolved)?;
                    Vec::new()
                }
            };
            for (socket, value) in out {
                values.insert(format!("{id}.{socket}"), value);
            }
        }
        Ok(values)
    }

    /// Evaluates the DAG and extracts one named output socket.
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

    /// Returns `true` when any node in this DAG reads the `"GreasePencil"` AOV pass.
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

    /// Applies the DAG to an RGBA8 frame in place (K-CMP1.4 wiring for
    /// previews and video export): the frame becomes the `Combined` AOV
    /// input and the unique `Viewer` node's image becomes the result
    /// (converted back to RGBA8). A dedicated Composite output node
    /// arrives with K-CMP2; until then exactly one `Viewer` is required.
    pub fn apply_to_rgba8(
        &self,
        width: u32,
        height: u32,
        rgba: &mut [u8],
        backend: DagEvalBackend,
    ) -> Result<(), String> {
        self.apply_to_rgba8_with_passes(width, height, rgba, BTreeMap::new(), backend)
    }

    /// Applies the DAG to an RGBA8 frame in place with additional named AOV
    /// passes (e.g. `"GreasePencil"`). `"Combined"` is populated from `rgba`.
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
        // Delegate final-image selection to evaluate_final_image below
        // (kept inline here to preserve the RGBA8-specific error wording).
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

    /// Evaluates the DAG and returns the unique `Viewer` node's image
    /// (K-CMP9 VSE unification entry point; same selection rule as
    /// `apply_to_rgba8` but on FloatImage inputs via the context).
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

fn decl_map(decls: &[DagSocketDecl], ctx: &str, what: &str) -> Result<BTreeMap<String, SocketType>, String> {
    let mut map: BTreeMap<String, SocketType> = BTreeMap::new();
    for decl in decls {
        if map.insert(decl.name.clone(), decl.socket_type).is_some() {
            return Err(format!(
                "[CHECK] Compositor DAG {ctx} duplicate {what} declaration '{}'",
                decl.name
            ));
        }
    }
    Ok(map)
}

/// Validates one embedded template: body DAG well-formed in-template, and
/// body boundary nodes matching the declared interface exactly.
fn validate_template(template: &DagTemplate, ctx_node: &str) -> Result<(), String> {
    template.dag.validate_impl(true)?;
    let declared_inputs = decl_map(&template.inputs, ctx_node, "input")?;
    let declared_outputs = decl_map(&template.outputs, ctx_node, "output")?;
    let mut body_inputs: BTreeMap<String, SocketType> = BTreeMap::new();
    let mut body_outputs: BTreeMap<String, SocketType> = BTreeMap::new();
    for node in &template.dag.nodes {
        match &node.kind {
            DagNodeKind::GroupInput { name, socket_type } => {
                if body_inputs.insert(name.clone(), *socket_type).is_some() {
                    return Err(format!(
                        "[CHECK] Compositor DAG node '{ctx_node}' template duplicate group input '{name}'"
                    ));
                }
            }
            DagNodeKind::GroupOutput { name, socket_type } => {
                if body_outputs.insert(name.clone(), *socket_type).is_some() {
                    return Err(format!(
                        "[CHECK] Compositor DAG node '{ctx_node}' template duplicate group output '{name}'"
                    ));
                }
            }
            _ => {}
        }
    }
    if body_inputs != declared_inputs {
        return Err(format!(
            "[CHECK] Compositor DAG node '{ctx_node}' template input interface mismatch (declared {declared_inputs:?} vs body {body_inputs:?})"
        ));
    }
    if body_outputs != declared_outputs {
        return Err(format!(
            "[CHECK] Compositor DAG node '{ctx_node}' template output interface mismatch (declared {declared_outputs:?} vs body {body_outputs:?})"
        ));
    }
    Ok(())
}

fn resolve_linked(
    values: &BTreeMap<String, DagValue>,
    incoming: &HashMap<(String, String), &DagLink>,
    node_id: &str,
    socket: &str,
) -> Result<DagValue, String> {
    let link = incoming
        .get(&(node_id.to_string(), socket.to_string()))
        .ok_or_else(|| {
            format!("[CHECK] Compositor DAG node '{node_id}' input '{socket}' is not linked")
        })?;
    let key = format!("{}.{}", link.from_node, link.from_socket);
    values.get(&key).cloned().ok_or_else(|| {
        format!("[CHECK] Compositor DAG link '{key}' has no evaluated value")
    })
}

fn eval_template_instance(
    node_id: &str,
    template: &DagTemplate,
    ctx: &DagEvalContext,
    depth: usize,
    backend: DagEvalBackend,
    values: &BTreeMap<String, DagValue>,
    incoming: &HashMap<(String, String), &DagLink>,
) -> Result<Vec<(String, DagValue)>, String> {
    let mut overrides: BTreeMap<String, DagValue> = BTreeMap::new();
    for decl in &template.inputs {
        let v = resolve_linked(values, incoming, node_id, &decl.name)?;
        if v.socket_type() != decl.socket_type {
            return Err(format!(
                "[CHECK] Compositor DAG node '{node_id}' group input '{}' expected {}, got {}",
                decl.name,
                decl.socket_type.name(),
                v.socket_type().name()
            ));
        }
        overrides.insert(decl.name.clone(), v);
    }
    let mut sub_outputs: BTreeMap<String, DagValue> = BTreeMap::new();
    template
        .dag
        .eval_nodes(ctx, &overrides, depth + 1, true, backend, &mut sub_outputs)?;
    let mut outs: Vec<(String, DagValue)> = Vec::with_capacity(template.outputs.len());
    for decl in &template.outputs {
        let v = sub_outputs.get(&decl.name).cloned().ok_or_else(|| {
            format!(
                "[CHECK] Compositor DAG node '{node_id}' template produced no output '{}'",
                decl.name
            )
        })?;
        if v.socket_type() != decl.socket_type {
            return Err(format!(
                "[CHECK] Compositor DAG node '{node_id}' group output '{}' expected {}, got {}",
                decl.name,
                decl.socket_type.name(),
                v.socket_type().name()
            ));
        }
        outs.push((decl.name.clone(), v));
    }
    Ok(outs)
}

fn eval_repeat_zone(
    node_id: &str,
    body: &DagTemplate,
    iterations: usize,
    carried: &[String],
    ctx: &DagEvalContext,
    depth: usize,
    backend: DagEvalBackend,
    values: &BTreeMap<String, DagValue>,
    incoming: &HashMap<(String, String), &DagLink>,
) -> Result<Vec<(String, DagValue)>, String> {
    if iterations == 0 {
        return Err(format!(
            "[CHECK] Compositor DAG node '{node_id}' repeat zone iterations must be >= 1"
        ));
    }
    let mut base: BTreeMap<String, DagValue> = BTreeMap::new();
    for decl in &body.inputs {
        let v = resolve_linked(values, incoming, node_id, &decl.name)?;
        if v.socket_type() != decl.socket_type {
            return Err(format!(
                "[CHECK] Compositor DAG node '{node_id}' repeat input '{}' expected {}, got {}",
                decl.name,
                decl.socket_type.name(),
                v.socket_type().name()
            ));
        }
        base.insert(decl.name.clone(), v);
    }
    let mut carried_state: BTreeMap<String, DagValue> = BTreeMap::new();
    for name in carried {
        let v = base.get(name).cloned().ok_or_else(|| {
            format!(
                "[CHECK] Compositor DAG node '{node_id}' carried socket '{name}' has no initial input value"
            )
        })?;
        carried_state.insert(name.clone(), v);
    }
    let mut last: BTreeMap<String, DagValue> = BTreeMap::new();
    for _ in 0..iterations {
        let mut overrides = base.clone();
        for (name, v) in &carried_state {
            overrides.insert(name.clone(), v.clone());
        }
        let mut sub_outputs: BTreeMap<String, DagValue> = BTreeMap::new();
        body.dag
            .eval_nodes(ctx, &overrides, depth + 1, true, backend, &mut sub_outputs)?;
        for name in carried {
            let v = sub_outputs.get(name).cloned().ok_or_else(|| {
                format!(
                    "[CHECK] Compositor DAG node '{node_id}' repeat body produced no carried output '{name}'"
                )
            })?;
            carried_state.insert(name.clone(), v);
        }
        last = sub_outputs;
    }
    let mut outs: Vec<(String, DagValue)> = Vec::with_capacity(body.outputs.len());
    for decl in &body.outputs {
        let v = last.get(&decl.name).cloned().ok_or_else(|| {
            format!(
                "[CHECK] Compositor DAG node '{node_id}' repeat body produced no output '{}'",
                decl.name
            )
        })?;
        if v.socket_type() != decl.socket_type {
            return Err(format!(
                "[CHECK] Compositor DAG node '{node_id}' repeat output '{}' expected {}, got {}",
                decl.name,
                decl.socket_type.name(),
                v.socket_type().name()
            ));
        }
        outs.push((decl.name.clone(), v));
    }
    Ok(outs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gray(w: u32, h: u32, values: &[f32]) -> FloatImage {
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for &v in values {
            data.extend_from_slice(&[v, v, v, 1.0]);
        }
        FloatImage::new(w, h, data).unwrap()
    }

    fn link(from_node: &str, from_socket: &str, to_node: &str, to_socket: &str) -> DagLink {
        DagLink {
            from_node: from_node.to_string(),
            from_socket: from_socket.to_string(),
            to_node: to_node.to_string(),
            to_socket: to_socket.to_string(),
        }
    }

    fn decl(name: &str, socket_type: SocketType) -> DagSocketDecl {
        DagSocketDecl {
            name: name.to_string(),
            socket_type,
        }
    }

    fn aov_node(id: &str, channel: AovChannel) -> DagNode {
        DagNode {
            id: id.to_string(),
            kind: DagNodeKind::AovImageInput { channel },
        }
    }

    /// Diamond: Combined -&gt; Blur, Specular -&gt; BrightContrast, both -&gt; Mix -&gt; Viewer.
    /// Analytic oracle (2x1 gray): blur([0,1], r=1) = [1/3, 2/3];
    /// bright([1,0], b=+0.25, c=1) = [1.25, 0.25]; mix f=0.5 -&gt; [19/24, 11/24].
    /// Insertion order must not matter (topological evaluation).
    #[test]
    fn dag_branching_mix_evaluates_independently_of_insertion_order() {
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(2, 1, &[0.0, 1.0]));
        inputs.insert(AovChannel::Specular, gray(2, 1, &[1.0, 0.0]));

        let nodes = vec![
            DagNode {
                id: "combined".into(),
                kind: DagNodeKind::AovImageInput {
                    channel: AovChannel::Combined,
                },
            },
            DagNode {
                id: "specular".into(),
                kind: DagNodeKind::AovImageInput {
                    channel: AovChannel::Specular,
                },
            },
            DagNode {
                id: "blur".into(),
                kind: DagNodeKind::Blur {
                            radius: 1,
                            blur_type: BlurType::Box,
                            sigma: 1.0,
                        },
            },
            DagNode {
                id: "bright".into(),
                kind: DagNodeKind::BrightContrast {
                    brightness: 0.25,
                    contrast: 1.0,
                },
            },
            DagNode {
                id: "mix".into(),
                kind: DagNodeKind::Mix { factor: 0.5 },
            },
            DagNode {
                id: "viewer".into(),
                kind: DagNodeKind::Viewer,
            },
        ];
        let links = vec![
            link("combined", "image", "blur", "image"),
            link("specular", "image", "bright", "image"),
            link("blur", "image", "mix", "image_a"),
            link("bright", "image", "mix", "image_b"),
            link("mix", "image", "viewer", "image"),
        ];
        let dag = CompositorDag { nodes, links };
        let out = dag
            .evaluate_output("viewer", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert!((out.data[0] - 19.0 / 24.0).abs() < 1e-6, "px0 mix: {}", out.data[0]);
        assert!((out.data[4] - 11.0 / 24.0).abs() < 1e-6, "px1 mix: {}", out.data[4]);
        assert!((out.data[7] - 1.0).abs() < 1e-6, "alpha preserved");

        // Reversed declaration order evaluates identically.
        let mut shuffled = dag.clone();
        shuffled.nodes.reverse();
        shuffled.links.reverse();
        let out2 = shuffled
            .evaluate_output("viewer", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert_eq!(out.data, out2.data);
        assert_eq!(dag.topological_order().unwrap(), shuffled.topological_order().unwrap());
    }

    /// A linked Float socket must override the Mix kind's default factor —
    /// behavior the legacy linear chain cannot express.
    /// Oracle: blur as above, bright as above, f=0.25 -&gt; px0 = 1/3*0.75 + 1.25*0.25 = 0.5625.
    #[test]
    fn dag_float_socket_drives_mix_factor() {
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(2, 1, &[0.0, 1.0]));
        inputs.insert(AovChannel::Specular, gray(2, 1, &[1.0, 0.0]));
        let dag = CompositorDag {
            nodes: vec![
                DagNode {
                    id: "combined".into(),
                    kind: DagNodeKind::AovImageInput {
                        channel: AovChannel::Combined,
                    },
                },
                DagNode {
                    id: "specular".into(),
                    kind: DagNodeKind::AovImageInput {
                        channel: AovChannel::Specular,
                    },
                },
                DagNode {
                    id: "blur".into(),
                    kind: DagNodeKind::Blur {
                            radius: 1,
                            blur_type: BlurType::Box,
                            sigma: 1.0,
                        },
                },
                DagNode {
                    id: "bright".into(),
                    kind: DagNodeKind::BrightContrast {
                        brightness: 0.25,
                        contrast: 1.0,
                    },
                },
                DagNode {
                    id: "factor".into(),
                    kind: DagNodeKind::ValueInput { value: 0.25 },
                },
                DagNode {
                    id: "mix".into(),
                    kind: DagNodeKind::Mix { factor: 0.5 },
                },
            ],
            links: vec![
                link("combined", "image", "blur", "image"),
                link("specular", "image", "bright", "image"),
                link("blur", "image", "mix", "image_a"),
                link("bright", "image", "mix", "image_b"),
                link("factor", "value", "mix", "factor"),
            ],
        };
        let out = dag
            .evaluate_output("mix", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert!((out.data[0] - 0.5625).abs() < 1e-6, "px0: {}", out.data[0]);
        // Distinct from the unlinked-default oracle (19/24): the socket drove it.
        assert!((out.data[0] - 19.0 / 24.0).abs() > 0.1);
    }

    #[test]
    fn dag_cycle_type_and_link_errors_are_checked() {
        // Cycle: a <-> b through Viewer pass-throughs.
        let cyclic = CompositorDag {
            nodes: vec![
                DagNode {
                    id: "a".into(),
                    kind: DagNodeKind::Viewer,
                },
                DagNode {
                    id: "b".into(),
                    kind: DagNodeKind::Viewer,
                },
            ],
            links: vec![
                link("a", "image", "b", "image"),
                link("b", "image", "a", "image"),
            ],
        };
        let err = cyclic.validate().unwrap_err();
        assert!(err.contains("[CHECK]") && err.contains("cycle"), "cycle err: {err}");

        // Socket type mismatch: Float output into Image input.
        let mismatched = CompositorDag {
            nodes: vec![
                DagNode {
                    id: "factor".into(),
                    kind: DagNodeKind::ValueInput { value: 0.5 },
                },
                DagNode {
                    id: "blur".into(),
                    kind: DagNodeKind::Blur {
                            radius: 1,
                            blur_type: BlurType::Box,
                            sigma: 1.0,
                        },
                },
            ],
            links: vec![link("factor", "value", "blur", "image")],
        };
        let err = mismatched.validate().unwrap_err();
        assert!(err.contains("socket type mismatch"), "mismatch err: {err}");

        // Unknown node, unknown socket, duplicate driver, duplicate id.
        let unknown_node = CompositorDag {
            nodes: vec![DagNode {
                id: "blur".into(),
                kind: DagNodeKind::Blur {
                            radius: 1,
                            blur_type: BlurType::Box,
                            sigma: 1.0,
                        },
            }],
            links: vec![link("ghost", "image", "blur", "image")],
        };
        assert!(unknown_node.validate().unwrap_err().contains("unknown"));

        let unknown_socket = CompositorDag {
            nodes: vec![
                DagNode {
                    id: "src".into(),
                    kind: DagNodeKind::AovImageInput {
                        channel: AovChannel::Combined,
                    },
                },
                DagNode {
                    id: "blur".into(),
                    kind: DagNodeKind::Blur {
                            radius: 1,
                            blur_type: BlurType::Box,
                            sigma: 1.0,
                        },
                },
            ],
            links: vec![link("src", "nope", "blur", "image")],
        };
        assert!(unknown_socket
            .validate()
            .unwrap_err()
            .contains("no output socket"));

        let duplicate_driver = CompositorDag {
            nodes: vec![
                DagNode {
                    id: "a".into(),
                    kind: DagNodeKind::AovImageInput {
                        channel: AovChannel::Combined,
                    },
                },
                DagNode {
                    id: "b".into(),
                    kind: DagNodeKind::AovImageInput {
                        channel: AovChannel::Depth,
                    },
                },
                DagNode {
                    id: "blur".into(),
                    kind: DagNodeKind::Blur {
                            radius: 1,
                            blur_type: BlurType::Box,
                            sigma: 1.0,
                        },
                },
            ],
            links: vec![
                link("a", "image", "blur", "image"),
                link("b", "image", "blur", "image"),
            ],
        };
        assert!(duplicate_driver
            .validate()
            .unwrap_err()
            .contains("multiple links"));

        let duplicate_id = CompositorDag {
            nodes: vec![
                DagNode {
                    id: "x".into(),
                    kind: DagNodeKind::Viewer,
                },
                DagNode {
                    id: "x".into(),
                    kind: DagNodeKind::Viewer,
                },
            ],
            links: vec![],
        };
        assert!(duplicate_id.validate().unwrap_err().contains("duplicate"));
    }

    #[test]
    fn dag_missing_inputs_are_checked_errors() {
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(1, 1, &[0.5]));
        // Mix with image_b unlinked.
        let dag = CompositorDag {
            nodes: vec![
                DagNode {
                    id: "combined".into(),
                    kind: DagNodeKind::AovImageInput {
                        channel: AovChannel::Combined,
                    },
                },
                DagNode {
                    id: "mix".into(),
                    kind: DagNodeKind::Mix { factor: 0.5 },
                },
            ],
            links: vec![link("combined", "image", "mix", "image_a")],
        };
        let err = dag.evaluate(&inputs).unwrap_err();
        assert!(err.contains("[CHECK]") && err.contains("image_b"), "missing err: {err}");

        // AOV input node whose channel is absent from the input map.
        let dag = CompositorDag {
            nodes: vec![DagNode {
                id: "depth".into(),
                kind: DagNodeKind::AovImageInput {
                    channel: AovChannel::Depth,
                },
            }],
            links: vec![],
        };
        let err = dag.evaluate(&inputs).unwrap_err();
        assert!(err.contains("missing AOV input"), "aov err: {err}");
    }

    #[test]
    fn dag_serde_roundtrip_and_link_defaults() {
        let dag = CompositorDag {
            nodes: vec![
                DagNode {
                    id: "factor".into(),
                    kind: DagNodeKind::ValueInput { value: 0.25 },
                },
                DagNode {
                    id: "mix".into(),
                    kind: DagNodeKind::Mix { factor: 0.5 },
                },
            ],
            links: vec![link("factor", "value", "mix", "factor")],
        };
        let json = serde_json::to_string(&dag).unwrap();
        let back: CompositorDag = serde_json::from_str(&json).unwrap();
        assert_eq!(dag, back);

        // Omitted `links` deserializes to an empty vec (serde default).
        let minimal = r#"{"nodes":[{"id":"v","kind":{"type":"value_input","value":0.25}}]}"#;
        let parsed: CompositorDag = serde_json::from_str(minimal).unwrap();
        assert_eq!(parsed.nodes.len(), 1);
        assert!(parsed.links.is_empty());
    }

    /// Template: image in -&gt; Blur(1) -&gt; BrightContrast(+0.25) -&gt; image out.
    /// Oracle on Combined [0,1]: blur [1/3, 2/3], then +0.25 -&gt; [7/12, 11/12].
    /// The grouped instance must equal both the analytic values and the
    /// flat (ungrouped) chain computing the same ops.
    #[test]
    fn dag_group_instance_matches_manual_chain() {
        let template = DagTemplate {
            inputs: vec![decl("image", SocketType::Image)],
            outputs: vec![decl("image", SocketType::Image)],
            dag: Box::new(CompositorDag {
                nodes: vec![
                    DagNode {
                        id: "gin".into(),
                        kind: DagNodeKind::GroupInput {
                            name: "image".into(),
                            socket_type: SocketType::Image,
                        },
                    },
                    DagNode {
                        id: "blur".into(),
                        kind: DagNodeKind::Blur {
                            radius: 1,
                            blur_type: BlurType::Box,
                            sigma: 1.0,
                        },
                    },
                    DagNode {
                        id: "bright".into(),
                        kind: DagNodeKind::BrightContrast {
                            brightness: 0.25,
                            contrast: 1.0,
                        },
                    },
                    DagNode {
                        id: "gout".into(),
                        kind: DagNodeKind::GroupOutput {
                            name: "image".into(),
                            socket_type: SocketType::Image,
                        },
                    },
                ],
                links: vec![
                    link("gin", "value", "blur", "image"),
                    link("blur", "image", "bright", "image"),
                    link("bright", "image", "gout", "value"),
                ],
            }),
        };
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(2, 1, &[0.0, 1.0]));
        let grouped = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                DagNode {
                    id: "grp".into(),
                    kind: DagNodeKind::GroupInstance {
                        template: Box::new(template.clone()),
                    },
                },
            ],
            links: vec![link("src", "image", "grp", "image")],
        };
        let out = grouped
            .evaluate_output("grp", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert!((out.data[0] - 7.0 / 12.0).abs() < 1e-6, "grouped px0: {}", out.data[0]);
        assert!((out.data[4] - 11.0 / 12.0).abs() < 1e-6, "grouped px1: {}", out.data[4]);

        // Same ops without grouping must produce identical pixels.
        let flat = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                DagNode {
                    id: "blur".into(),
                    kind: DagNodeKind::Blur {
                            radius: 1,
                            blur_type: BlurType::Box,
                            sigma: 1.0,
                        },
                },
                DagNode {
                    id: "bright".into(),
                    kind: DagNodeKind::BrightContrast {
                        brightness: 0.25,
                        contrast: 1.0,
                    },
                },
            ],
            links: vec![
                link("src", "image", "blur", "image"),
                link("blur", "image", "bright", "image"),
            ],
        };
        let flat_out = flat
            .evaluate_output("bright", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert_eq!(out.data, flat_out.data);
    }

    /// Repeat body: image in -&gt; BrightContrast(+0.1) -&gt; image out, carried
    /// `image` socket. 3 iterations over 0.0 must accumulate to 0.3;
    /// 1 iteration must give exactly one step (0.1) — proving the loop,
    /// not a single pass, ran.
    #[test]
    fn dag_repeat_zone_accumulates_carried_image() {
        let body = DagTemplate {
            inputs: vec![decl("image", SocketType::Image)],
            outputs: vec![decl("image", SocketType::Image)],
            dag: Box::new(CompositorDag {
                nodes: vec![
                    DagNode {
                        id: "gin".into(),
                        kind: DagNodeKind::GroupInput {
                            name: "image".into(),
                            socket_type: SocketType::Image,
                        },
                    },
                    DagNode {
                        id: "step".into(),
                        kind: DagNodeKind::BrightContrast {
                            brightness: 0.1,
                            contrast: 1.0,
                        },
                    },
                    DagNode {
                        id: "gout".into(),
                        kind: DagNodeKind::GroupOutput {
                            name: "image".into(),
                            socket_type: SocketType::Image,
                        },
                    },
                ],
                links: vec![
                    link("gin", "value", "step", "image"),
                    link("step", "image", "gout", "value"),
                ],
            }),
        };
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(1, 1, &[0.0]));
        for (iterations, expected) in [(1usize, 0.1f32), (3usize, 0.3f32)] {
            let dag = CompositorDag {
                nodes: vec![
                    aov_node("src", AovChannel::Combined),
                    DagNode {
                        id: "rep".into(),
                        kind: DagNodeKind::RepeatZone {
                            iterations,
                            carried: vec!["image".to_string()],
                            body: Box::new(body.clone()),
                        },
                    },
                ],
                links: vec![link("src", "image", "rep", "image")],
            };
            let out = dag
                .evaluate_output("rep", "image", &inputs)
                .unwrap()
                .as_image()
                .unwrap()
                .clone();
            assert!(
                (out.data[0] - expected).abs() < 1e-6,
                "iterations={iterations} px0 {} != {expected}",
                out.data[0]
            );
        }
    }

    /// Bundle round-trip: ValueInput(0.25) -&gt; BundleCreate{factor: Float}
    /// -&gt; Unbundle -&gt; Mix.factor reproduces the K-CMP1.1 float-socket
    /// oracle (px0 = 0.5625).
    #[test]
    fn dag_bundle_carries_typed_values_to_mix() {
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(2, 1, &[0.0, 1.0]));
        inputs.insert(AovChannel::Specular, gray(2, 1, &[1.0, 0.0]));
        let dag = CompositorDag {
            nodes: vec![
                aov_node("combined", AovChannel::Combined),
                aov_node("specular", AovChannel::Specular),
                DagNode {
                    id: "blur".into(),
                    kind: DagNodeKind::Blur {
                            radius: 1,
                            blur_type: BlurType::Box,
                            sigma: 1.0,
                        },
                },
                DagNode {
                    id: "bright".into(),
                    kind: DagNodeKind::BrightContrast {
                        brightness: 0.25,
                        contrast: 1.0,
                    },
                },
                DagNode {
                    id: "factor".into(),
                    kind: DagNodeKind::ValueInput { value: 0.25 },
                },
                DagNode {
                    id: "bundle".into(),
                    kind: DagNodeKind::BundleCreate {
                        fields: vec![decl("factor", SocketType::Float)],
                    },
                },
                DagNode {
                    id: "unbundle".into(),
                    kind: DagNodeKind::Unbundle {
                        fields: vec![decl("factor", SocketType::Float)],
                    },
                },
                DagNode {
                    id: "mix".into(),
                    kind: DagNodeKind::Mix { factor: 0.5 },
                },
            ],
            links: vec![
                link("combined", "image", "blur", "image"),
                link("specular", "image", "bright", "image"),
                link("factor", "value", "bundle", "factor"),
                link("bundle", "bundle", "unbundle", "bundle"),
                link("blur", "image", "mix", "image_a"),
                link("bright", "image", "mix", "image_b"),
                link("unbundle", "factor", "mix", "factor"),
            ],
        };
        let out = dag
            .evaluate_output("mix", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert!((out.data[0] - 0.5625).abs() < 1e-6, "bundled factor px0: {}", out.data[0]);
    }

    /// Split wipe oracles: Vertical f=0.5 on 4x1 picks A,A,B,B left-to-right;
    /// Horizontal f=0.5 on 1x4 picks A,A,B,B top-to-bottom.
    #[test]
    fn dag_split_wipes_analytically() {
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(4, 1, &[1.0, 1.0, 1.0, 1.0]));
        inputs.insert(AovChannel::Specular, gray(4, 1, &[0.0, 0.0, 0.0, 0.0]));
        let vertical = CompositorDag {
            nodes: vec![
                aov_node("a", AovChannel::Combined),
                aov_node("b", AovChannel::Specular),
                DagNode {
                    id: "split".into(),
                    kind: DagNodeKind::Split {
                        axis: SplitAxis::Vertical,
                        factor: 0.5,
                    },
                },
            ],
            links: vec![
                link("a", "image", "split", "image_a"),
                link("b", "image", "split", "image_b"),
            ],
        };
        let out = vertical
            .evaluate_output("split", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        let row: Vec<f32> = (0..4).map(|x| out.data[x * 4]).collect();
        assert_eq!(row, vec![1.0, 1.0, 0.0, 0.0], "vertical wipe row: {row:?}");

        let mut inputs_h = BTreeMap::new();
        inputs_h.insert(AovChannel::Combined, gray(1, 4, &[1.0, 1.0, 1.0, 1.0]));
        inputs_h.insert(AovChannel::Specular, gray(1, 4, &[0.0, 0.0, 0.0, 0.0]));
        let horizontal = CompositorDag {
            nodes: vec![
                aov_node("a", AovChannel::Combined),
                aov_node("b", AovChannel::Specular),
                DagNode {
                    id: "split".into(),
                    kind: DagNodeKind::Split {
                        axis: SplitAxis::Horizontal,
                        factor: 0.5,
                    },
                },
            ],
            links: vec![
                link("a", "image", "split", "image_a"),
                link("b", "image", "split", "image_b"),
            ],
        };
        let out = horizontal
            .evaluate_output("split", "image", &inputs_h)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        let col: Vec<f32> = (0..4).map(|y| out.data[y * 4]).collect();
        assert_eq!(col, vec![1.0, 1.0, 0.0, 0.0], "horizontal wipe column: {col:?}");
    }

    #[test]
    fn dag_group_repeat_and_split_errors_are_checked() {
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(1, 1, &[0.5]));

        // Repeat iterations == 0.
        let identity_body = DagTemplate {
            inputs: vec![decl("image", SocketType::Image)],
            outputs: vec![decl("image", SocketType::Image)],
            dag: Box::new(CompositorDag {
                nodes: vec![
                    DagNode {
                        id: "gin".into(),
                        kind: DagNodeKind::GroupInput {
                            name: "image".into(),
                            socket_type: SocketType::Image,
                        },
                    },
                    DagNode {
                        id: "gout".into(),
                        kind: DagNodeKind::GroupOutput {
                            name: "image".into(),
                            socket_type: SocketType::Image,
                        },
                    },
                ],
                links: vec![link("gin", "value", "gout", "value")],
            }),
        };
        let zero_iterations = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                DagNode {
                    id: "rep".into(),
                    kind: DagNodeKind::RepeatZone {
                        iterations: 0,
                        carried: vec!["image".to_string()],
                        body: Box::new(identity_body.clone()),
                    },
                },
            ],
            links: vec![link("src", "image", "rep", "image")],
        };
        assert!(zero_iterations
            .validate()
            .unwrap_err()
            .contains("iterations must be >= 1"));

        // Carried socket outside the body interface.
        let bad_carried = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                DagNode {
                    id: "rep".into(),
                    kind: DagNodeKind::RepeatZone {
                        iterations: 2,
                        carried: vec!["nope".to_string()],
                        body: Box::new(identity_body.clone()),
                    },
                },
            ],
            links: vec![link("src", "image", "rep", "image")],
        };
        assert!(bad_carried.validate().unwrap_err().contains("carried socket"));

        // Template interface mismatch: declared output has no boundary node.
        let mut mismatched_template = identity_body.clone();
        mismatched_template.outputs = vec![decl("other", SocketType::Image)];
        let mismatched = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                DagNode {
                    id: "grp".into(),
                    kind: DagNodeKind::GroupInstance {
                        template: Box::new(mismatched_template),
                    },
                },
            ],
            links: vec![link("src", "image", "grp", "image")],
        };
        assert!(mismatched
            .validate()
            .unwrap_err()
            .contains("interface mismatch"));

        // Group boundary at top level.
        let stray_boundary = CompositorDag {
            nodes: vec![DagNode {
                id: "gin".into(),
                kind: DagNodeKind::GroupInput {
                    name: "image".into(),
                    socket_type: SocketType::Image,
                },
            }],
            links: vec![],
        };
        assert!(stray_boundary
            .validate()
            .unwrap_err()
            .contains("outside a template"));

        // Unbundle field absent from the bundle at evaluation time.
        let missing_field = CompositorDag {
            nodes: vec![
                DagNode {
                    id: "factor".into(),
                    kind: DagNodeKind::ValueInput { value: 0.25 },
                },
                DagNode {
                    id: "bundle".into(),
                    kind: DagNodeKind::BundleCreate {
                        fields: vec![decl("factor", SocketType::Float)],
                    },
                },
                DagNode {
                    id: "unbundle".into(),
                    kind: DagNodeKind::Unbundle {
                        fields: vec![decl("missing", SocketType::Float)],
                    },
                },
            ],
            links: vec![
                link("factor", "value", "bundle", "factor"),
                link("bundle", "bundle", "unbundle", "bundle"),
            ],
        };
        let err = missing_field.evaluate(&inputs).unwrap_err();
        assert!(err.contains("bundle has no field 'missing'"), "missing field err: {err}");

        // Split dimension mismatch.
        let mut dim_inputs = BTreeMap::new();
        dim_inputs.insert(AovChannel::Combined, gray(2, 1, &[1.0, 1.0]));
        dim_inputs.insert(AovChannel::Specular, gray(1, 1, &[0.0]));
        let bad_split = CompositorDag {
            nodes: vec![
                aov_node("a", AovChannel::Combined),
                aov_node("b", AovChannel::Specular),
                DagNode {
                    id: "split".into(),
                    kind: DagNodeKind::Split {
                        axis: SplitAxis::Vertical,
                        factor: 0.5,
                    },
                },
            ],
            links: vec![
                link("a", "image", "split", "image_a"),
                link("b", "image", "split", "image_b"),
            ],
        };
        assert!(bad_split
            .evaluate(&dim_inputs)
            .unwrap_err()
            .contains("split input dimensions differ"));
    }

    /// Nesting deeper than the evaluator cap is rejected with `[CHECK]`
    /// instead of recursing unboundedly.
    #[test]
    fn dag_excessive_group_nesting_is_checked() {
        fn wrap(inner: DagTemplate) -> DagTemplate {
            DagTemplate {
                inputs: vec![decl("image", SocketType::Image)],
                outputs: vec![decl("image", SocketType::Image)],
                dag: Box::new(CompositorDag {
                    nodes: vec![
                        DagNode {
                            id: "gin".into(),
                            kind: DagNodeKind::GroupInput {
                                name: "image".into(),
                                socket_type: SocketType::Image,
                            },
                        },
                        DagNode {
                            id: "inner".into(),
                            kind: DagNodeKind::GroupInstance {
                                template: Box::new(inner),
                            },
                        },
                        DagNode {
                            id: "gout".into(),
                            kind: DagNodeKind::GroupOutput {
                                name: "image".into(),
                                socket_type: SocketType::Image,
                            },
                        },
                    ],
                    links: vec![
                        link("gin", "value", "inner", "image"),
                        link("inner", "image", "gout", "value"),
                    ],
                }),
            }
        }
        // Identity template, then wrapped MAX+2 times by hand-built nesting.
        let mut template = DagTemplate {
            inputs: vec![decl("image", SocketType::Image)],
            outputs: vec![decl("image", SocketType::Image)],
            dag: Box::new(CompositorDag {
                nodes: vec![
                    DagNode {
                        id: "gin".into(),
                        kind: DagNodeKind::GroupInput {
                            name: "image".into(),
                            socket_type: SocketType::Image,
                        },
                    },
                    DagNode {
                        id: "gout".into(),
                        kind: DagNodeKind::GroupOutput {
                            name: "image".into(),
                            socket_type: SocketType::Image,
                        },
                    },
                ],
                links: vec![link("gin", "value", "gout", "value")],
            }),
        };
        for _ in 0..(MAX_NESTING_DEPTH + 2) {
            template = wrap(template);
        }
        let dag = CompositorDag {
            nodes: vec![
                DagNode {
                    id: "src".into(),
                    kind: DagNodeKind::AovImageInput {
                        channel: AovChannel::Combined,
                    },
                },
                DagNode {
                    id: "grp".into(),
                    kind: DagNodeKind::GroupInstance {
                        template: Box::new(template),
                    },
                },
            ],
            links: vec![link("src", "image", "grp", "image")],
        };
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(1, 1, &[0.5]));
        let err = dag.evaluate(&inputs).unwrap_err();
        assert!(err.contains("nesting exceeds depth limit"), "depth err: {err}");
    }

    /// GPU backend must match the CPU evaluator within the <0.5% gate
    /// tolerance on a graph exercising blur + color balance (pow path) +
    /// mix. Skips (documented) when no adapter exists on this machine.
    #[test]
    fn dag_gpu_backend_matches_cpu_within_half_percent() {
        let mut inputs = BTreeMap::new();
        inputs.insert(
            AovChannel::Combined,
            gray(4, 2, &[0.0, 0.25, 0.5, 1.0, 0.75, 0.5, 0.25, 0.0]),
        );
        inputs.insert(
            AovChannel::Specular,
            gray(4, 2, &[1.0, 0.0, 0.5, 0.25, 0.0, 1.0, 0.75, 0.5]),
        );
        let dag = CompositorDag {
            nodes: vec![
                aov_node("combined", AovChannel::Combined),
                aov_node("specular", AovChannel::Specular),
                DagNode {
                    id: "blur".into(),
                    kind: DagNodeKind::Blur {
                            radius: 1,
                            blur_type: BlurType::Box,
                            sigma: 1.0,
                        },
                },
                DagNode {
                    id: "grade".into(),
                    kind: DagNodeKind::ColorBalance {
                        lift: [0.05, 0.0, -0.02],
                        gamma: [1.1, 1.0, 0.9],
                        gain: [1.05, 1.0, 0.95],
                        mode: ColorBalanceMode::LegacyLgg,
                        offset: [0.0; 3],
                        power: [1.0; 3],
                        slope: [1.0; 3],
                        factor: 1.0,
                        input_temperature: 6500.0,
                        input_tint: 10.0,
                        output_temperature: 6500.0,
                        output_tint: 10.0,
                    },
                },
                DagNode {
                    id: "mix".into(),
                    kind: DagNodeKind::Mix { factor: 0.4 },
                },
            ],
            links: vec![
                link("combined", "image", "blur", "image"),
                link("specular", "image", "grade", "image"),
                link("blur", "image", "mix", "image_a"),
                link("grade", "image", "mix", "image_b"),
            ],
        };
        let cpu = dag
            .evaluate_output("mix", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        let gpu = match dag.evaluate_with_backend(&inputs, DagEvalBackend::Gpu) {
            Ok(all) => all
                .get("mix.image")
                .and_then(|v| v.as_image())
                .expect("gpu mix output")
                .clone(),
            Err(e) if e.contains("no compatible wgpu adapter") => {
                eprintln!("SKIP GPU-vs-CPU oracle: {e}");
                return;
            }
            Err(e) => panic!("GPU DAG evaluation failed: {e}"),
        };
        assert_eq!((gpu.width, gpu.height), (cpu.width, cpu.height));
        for (i, (g, c)) in gpu.data.iter().zip(cpu.data.iter()).enumerate() {
            let tol = 0.005 * c.abs().max(1.0);
            assert!(
                (g - c).abs() <= tol,
                "idx {i}: gpu {g} vs cpu {c} (tol {tol})"
            );
        }
    }

    /// K-CMP1.4 wiring helper: RGBA8 in -&gt; Combined AOV -&gt; DAG -&gt; unique
    /// Viewer -&gt; RGBA8 out. ColorBalance gain x2 on R saturates px1's red
    /// (255) and doubles px0's (128 -&gt; 255 clamped); G/B untouched.
    #[test]
    fn dag_apply_to_rgba8_via_unique_viewer() {
        let dag = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                DagNode {
                    id: "grade".into(),
                    kind: DagNodeKind::ColorBalance {
                        lift: [0.0; 3],
                        gamma: [1.0; 3],
                        gain: [2.0, 1.0, 1.0],
                        mode: ColorBalanceMode::LegacyLgg,
                        offset: [0.0; 3],
                        power: [1.0; 3],
                        slope: [1.0; 3],
                        factor: 1.0,
                        input_temperature: 6500.0,
                        input_tint: 10.0,
                        output_temperature: 6500.0,
                        output_tint: 10.0,
                    },
                },
                DagNode {
                    id: "viewer".into(),
                    kind: DagNodeKind::Viewer,
                },
            ],
            links: vec![
                link("src", "image", "grade", "image"),
                link("grade", "image", "viewer", "image"),
            ],
        };
        let mut rgba = vec![128u8, 64, 32, 255, 255, 255, 255, 255];
        dag.apply_to_rgba8(2, 1, &mut rgba, DagEvalBackend::Cpu)
            .expect("dag rgba8 apply ok");
        assert_eq!(rgba, vec![255, 64, 32, 255, 255, 255, 255, 255]);

        // Buffer length mismatch and missing Viewer are [CHECK] errors.
        let mut short = vec![0u8; 4];
        let err = dag
            .apply_to_rgba8(2, 1, &mut short, DagEvalBackend::Cpu)
            .unwrap_err();
        assert!(err.contains("buffer len"), "len err: {err}");

        let no_viewer = CompositorDag {
            nodes: vec![aov_node("src", AovChannel::Combined)],
            links: vec![],
        };
        let mut buf = vec![0u8; 8];
        let err = no_viewer
            .apply_to_rgba8(2, 1, &mut buf, DagEvalBackend::Cpu)
            .unwrap_err();
        assert!(err.contains("exactly one Viewer"), "viewer err: {err}");
    }

    /// K-CMP2.1: named context passes feed RenderLayers; BlankImage,
    /// SceneTime, Switch, SwitchView and RelativeToPixel evaluate to
    /// their analytic values through `evaluate_ctx`.
    #[test]
    fn dag_context_passes_blank_time_switch_and_relative() {
        let mut passes = BTreeMap::new();
        passes.insert("Depth".to_string(), gray(1, 1, &[0.25]));
        passes.insert("Combined".to_string(), gray(1, 1, &[0.75]));
        let ctx = DagEvalContext {
            frame: 42,
            time_s: 1.75,
            passes,
            strip: None,
        };
        let dag = CompositorDag {
            nodes: vec![
                DagNode {
                    id: "rl".into(),
                    kind: DagNodeKind::RenderLayers {
                        passes: vec!["Depth".into(), "Combined".into()],
                    },
                },
                DagNode {
                    id: "blank".into(),
                    kind: DagNodeKind::BlankImage {
                        width: 2,
                        height: 1,
                        color: [0.1, 0.2, 0.3, 1.0],
                    },
                },
                DagNode {
                    id: "time".into(),
                    kind: DagNodeKind::SceneTime,
                },
                DagNode {
                    id: "one".into(),
                    kind: DagNodeKind::ValueInput { value: 1.0 },
                },
                DagNode {
                    id: "sw".into(),
                    kind: DagNodeKind::Switch {
                        switch_default: false,
                    },
                },
                DagNode {
                    id: "zero".into(),
                    kind: DagNodeKind::ValueInput { value: 0.0 },
                },
                DagNode {
                    id: "swv".into(),
                    kind: DagNodeKind::SwitchView,
                },
                DagNode {
                    id: "vec".into(),
                    kind: DagNodeKind::VectorInput {
                        vector: [0.5, 0.25, 7.0],
                    },
                },
                DagNode {
                    id: "rel".into(),
                    kind: DagNodeKind::RelativeToPixel {
                        width: 200,
                        height: 100,
                    },
                },
            ],
            links: vec![
                link("blank", "image", "sw", "image_a"),
                link("rl", "Combined", "sw", "image_b"),
                link("one", "value", "sw", "switch"),
                link("blank", "image", "swv", "left"),
                link("rl", "Depth", "swv", "right"),
                link("zero", "value", "swv", "view"),
                link("vec", "vector", "rel", "vector"),
            ],
        };
        let all = dag.evaluate_ctx(&ctx, DagEvalBackend::Cpu).unwrap();
        let get = |key: &str| all.get(key).cloned().expect(key);
        // RenderLayers passes pass through unchanged.
        assert_eq!(
            get("rl.Depth").as_image().unwrap().data,
            gray(1, 1, &[0.25]).data
        );
        // BlankImage constant fill.
        let blank = get("blank.image").as_image().unwrap().clone();
        assert_eq!(blank.width, 2);
        assert_eq!(&blank.data[0..4], &[0.1, 0.2, 0.3, 1.0]);
        assert_eq!(&blank.data[4..8], &[0.1, 0.2, 0.3, 1.0]);
        // SceneTime scalars from context.
        assert_eq!(get("time.frame"), DagValue::Float(42.0));
        assert_eq!(get("time.seconds"), DagValue::Float(1.75));
        // Switch picks b (1.0), SwitchView picks left (view 0.0).
        assert_eq!(
            get("sw.image").as_image().unwrap().data,
            gray(1, 1, &[0.75]).data
        );
        assert_eq!(get("swv.image").as_image().unwrap().data, blank.data);
        // RelativeToPixel: (0.5*200, 0.25*100, 7) = (100, 25, 7).
        assert_eq!(get("rel.vector"), DagValue::Vector([100.0, 25.0, 7.0]));
    }

    /// DepthCombine picks the nearer image per pixel; a RenderLayers
    /// pass absent from the context is a `[CHECK]` error.
    #[test]
    fn dag_depth_combine_and_missing_pass_error() {
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(2, 1, &[1.0, 1.0]));
        inputs.insert(AovChannel::Specular, gray(2, 1, &[0.0, 0.0]));
        inputs.insert(AovChannel::Depth, gray(2, 1, &[0.1, 0.9]));
        inputs.insert(AovChannel::Normal, gray(2, 1, &[0.9, 0.1]));
        let dag = CompositorDag {
            nodes: vec![
                aov_node("a", AovChannel::Combined),
                aov_node("b", AovChannel::Specular),
                aov_node("da", AovChannel::Depth),
                aov_node("db", AovChannel::Normal),
                DagNode {
                    id: "dc".into(),
                    kind: DagNodeKind::DepthCombine { blur_radius: 0 },
                },
            ],
            links: vec![
                link("a", "image", "dc", "image_a"),
                link("da", "image", "dc", "depth_a"),
                link("b", "image", "dc", "image_b"),
                link("db", "image", "dc", "depth_b"),
            ],
        };
        let out = dag
            .evaluate_output("dc", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        // px0: da(0.1) nearer -&gt; A=1; px1: db(0.1) nearer -&gt; B=0.
        assert_eq!(out.data[0], 1.0);
        assert_eq!(out.data[4], 0.0);

        let missing = CompositorDag {
            nodes: vec![DagNode {
                id: "rl".into(),
                kind: DagNodeKind::RenderLayers {
                    passes: vec!["Nope".into()],
                },
            }],
            links: vec![],
        };
        let ctx = DagEvalContext::default();
        let err = missing.evaluate_ctx(&ctx, DagEvalBackend::Cpu).unwrap_err();
        assert!(err.contains("not present in evaluation context"), "missing err: {err}");
    }

    /// K-CMP2.2: file-backed Image (PNG + EXR), ImageInfo, coordinates,
    /// bokeh aperture, time curve and strip info evaluate analytically.
    #[test]
    fn dag_image_family_nodes_end_to_end() {
        let dir = std::env::temp_dir().join(format!("aetheria-cmp22-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let png_path = dir.join("in.png");
        image::RgbaImage::from_raw(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 255])
            .unwrap()
            .save_with_format(&png_path, image::ImageFormat::Png)
            .unwrap();
        let exr_path = dir.join("in.exr");
        {
            let mut imgs = BTreeMap::new();
            imgs.insert("beauty".to_string(), gray(1, 1, &[1.0]));
            crate::compositor::file_output::write_file_outputs(
                "fixture",
                &[crate::compositor::file_output::FileSlot {
                    name: "beauty".to_string(),
                    format: crate::compositor::file_output::FileOutputFormat::Exr,
                    path: String::new(),
                }],
                Some(exr_path.to_str().unwrap()),
                &imgs,
            )
            .unwrap();
        }
        let mut passes = BTreeMap::new();
        passes.insert("Combined".to_string(), gray(3, 2, &[0.5; 6]));
        let ctx = DagEvalContext {
            frame: 0,
            time_s: 0.0,
            passes,
            strip: Some(StripInfoData {
                channel: 3,
                start_frame: 10,
                end_frame: 40,
            }),
        };
        let dag = CompositorDag {
            nodes: vec![
                DagNode {
                    id: "img".into(),
                    kind: DagNodeKind::Image {
                        path: png_path.to_str().unwrap().to_string(),
                    },
                },
                DagNode {
                    id: "imgx".into(),
                    kind: DagNodeKind::Image {
                        path: exr_path.to_str().unwrap().to_string(),
                    },
                },
                DagNode {
                    id: "info".into(),
                    kind: DagNodeKind::ImageInfo,
                },
                DagNode {
                    id: "coords".into(),
                    kind: DagNodeKind::ImageCoordinates { width: 2, height: 2 },
                },
                DagNode {
                    id: "bokeh".into(),
                    kind: DagNodeKind::BokehImage {
                        size: 5,
                        blades: 4,
                        rotation_deg: 45.0,
                        ratio: 1.0,
                    },
                },
                DagNode {
                    id: "t".into(),
                    kind: DagNodeKind::ValueInput { value: 0.5 },
                },
                DagNode {
                    id: "curve".into(),
                    kind: DagNodeKind::TimeCurve {
                        points: vec![[2.0, 10.0], [0.0, 0.0], [1.0, 10.0]],
                    },
                },
                DagNode {
                    id: "strip".into(),
                    kind: DagNodeKind::StripInfo,
                },
            ],
            links: vec![
                link("img", "image", "info", "image"),
                link("t", "value", "curve", "time"),
            ],
        };
        let result = dag.evaluate_ctx(&ctx, DagEvalBackend::Cpu);
        let _ = std::fs::remove_dir_all(&dir);
        let all = result.unwrap();
        let get = |key: &str| all.get(key).cloned().expect(key);
        let img = get("img.image").as_image().unwrap().clone();
        assert_eq!(img.data, vec![1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0]);
        let imgx = get("imgx.image").as_image().unwrap().clone();
        assert!(
            (imgx.data[0] - 1.0).abs() < 1e-6 && (imgx.data[3] - 1.0).abs() < 1e-6,
            "exr px: {:?}",
            imgx.data
        );
        assert_eq!(get("info.width"), DagValue::Float(2.0));
        assert_eq!(get("info.height"), DagValue::Float(1.0));
        let coords = get("coords.image").as_image().unwrap().clone();
        assert!((coords.data[12] - 0.75).abs() < 1e-6 && (coords.data[13] - 0.75).abs() < 1e-6);
        let bok = get("bokeh.image").as_image().unwrap().clone();
        assert_eq!(bok.data[(2 * 5 + 2) * 4], 1.0, "bokeh center white");
        assert_eq!(bok.data[0], 0.0, "bokeh corner black");
        assert_eq!(get("curve.value"), DagValue::Float(5.0));
        assert_eq!(get("strip.start_frame"), DagValue::Float(10.0));
        assert_eq!(get("strip.duration"), DagValue::Float(30.0));
        assert_eq!(get("strip.channel"), DagValue::Float(3.0));
    }

    #[test]
    fn dag_image_missing_file_and_strip_context_are_checked() {
        let missing = CompositorDag {
            nodes: vec![DagNode {
                id: "img".into(),
                kind: DagNodeKind::Image {
                    path: "/nonexistent-aetheria-cmp22.png".to_string(),
                },
            }],
            links: vec![],
        };
        let err = missing
            .evaluate_ctx(&DagEvalContext::default(), DagEvalBackend::Cpu)
            .unwrap_err();
        assert!(err.contains("/nonexistent-aetheria-cmp22.png"), "missing err: {err}");

        let strip = CompositorDag {
            nodes: vec![DagNode {
                id: "strip".into(),
                kind: DagNodeKind::StripInfo,
            }],
            links: vec![],
        };
        let err = strip
            .evaluate_ctx(&DagEvalContext::default(), DagEvalBackend::Cpu)
            .unwrap_err();
        assert!(err.contains("strip context"), "strip err: {err}");
    }

    /// K-CMP3.1 analytic oracles for the blur family and pointwise
    /// filters, each discriminative against the legacy box/other paths.
    #[test]
    fn dag_blur_family_and_filter_nodes_analytic() {
        // FastGaussian sigma=1 on a 5x1 impulse: separable kernel applied
        // twice (H then V; on a single row the V pass is the identity
        // because clamped neighbors equal the row itself) -> center = 1/S
        // where S = sum(exp(-d^2/2)), d=-3..=3.
        let s: f32 = (-3..=3).map(|d| (-(d as f32).powi(2) / 2.0).exp()).sum();
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(5, 1, &[0.0, 0.0, 1.0, 0.0, 0.0]));
        let dag = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                DagNode {
                    id: "blur".into(),
                    kind: DagNodeKind::Blur {
                        radius: 1,
                        blur_type: BlurType::FastGaussian,
                        sigma: 1.0,
                    },
                },
            ],
            links: vec![link("src", "image", "blur", "image")],
        };
        let out = dag
            .evaluate_output("blur", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        let center = 1.0 / s;
        assert!(
            (out.data[8] - center).abs() < 1e-4,
            "gaussian center {} != {center}",
            out.data[8]
        );

        // Bilateral preserves the center value on an asymmetric ramp
        // where box blur would pull it to 0.4667.
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(3, 1, &[0.0, 0.5, 0.9]));
        let dag = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                DagNode {
                    id: "bil".into(),
                    kind: DagNodeKind::BilateralBlur {
                        sigma_color: 0.1,
                        sigma_space: 1.0,
                    },
                },
            ],
            links: vec![link("src", "image", "bil", "image")],
        };
        let out = dag
            .evaluate_output("bil", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert!(out.data[4] > 0.49, "bilateral center preserved: {}", out.data[4]);

        // Directional linear along +x, distance 2, 3 taps == box row.
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(5, 1, &[0.0, 0.0, 1.0, 0.0, 0.0]));
        let dag = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                DagNode {
                    id: "dir".into(),
                    kind: DagNodeKind::DirectionalBlur {
                        iterations: 3,
                        angle_deg: 0.0,
                        distance: 2.0,
                        mode: DirectionalMode::Linear,
                    },
                },
            ],
            links: vec![link("src", "image", "dir", "image")],
        };
        let out = dag
            .evaluate_output("dir", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        let want = [0.0f32, 1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0, 0.0];
        for x in 0..5 {
            assert!((out.data[x * 4] - want[x]).abs() < 1e-5, "dir x={x}");
        }

        // Sobel magnitude at a vertical step center = 4 (Blender pin).
        let mut step: Vec<f32> = Vec::new();
        for _row in 0..3 {
            step.extend_from_slice(&[0.0, 0.0, 1.0]);
        }
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(3, 3, &step));
        let dag = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                DagNode {
                    id: "flt".into(),
                    kind: DagNodeKind::Filter {
                        kind: FilterKind::Sobel,
                        factor: 1.0,
                    },
                },
            ],
            links: vec![link("src", "image", "flt", "image")],
        };
        let out = dag
            .evaluate_output("flt", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert!((out.data[(1 * 3 + 1) * 4] - 4.0).abs() < 1e-6, "sobel center");

        // Convolve identity kernel == input.
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(2, 1, &[0.25, 0.75]));
        let dag = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                DagNode {
                    id: "conv".into(),
                    kind: DagNodeKind::Convolve {
                        kernel: vec![0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0],
                        kernel_width: 3,
                        kernel_height: 3,
                    },
                },
                DagNode {
                    id: "pix".into(),
                    kind: DagNodeKind::Pixelate { pixel_size: 2 },
                },
                DagNode {
                    id: "post".into(),
                    kind: DagNodeKind::Posterize { steps: 2 },
                },
            ],
            links: vec![
                link("src", "image", "conv", "image"),
                link("src", "image", "pix", "image"),
                link("src", "image", "post", "image"),
            ],
        };
        let all = dag.evaluate(&inputs).unwrap();
        let get = |k: &str| all.get(k).unwrap().as_image().unwrap().data.clone();
        assert_eq!(get("conv.image"), inputs[&AovChannel::Combined].data);
        assert_eq!(get("pix.image"), vec![0.5, 0.5, 0.5, 1.0, 0.5, 0.5, 0.5, 1.0]);
        assert_eq!(get("post.image"), vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0]);
    }

    /// K-CMP3.2: FogGlow spreads the bright-pass impulse across the row
    /// (glare-only Mix=-1), Mix=+1 returns the original untouched,
    /// SunBeams keeps the sun pixel saturated, Streaks smear along angle.
    #[test]
    fn dag_glare_fog_mix_sun_and_streaks_analytic() {
        let glare_dag = |kind: GlareType, mix: f32, streaks: u32| CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                DagNode {
                    id: "gl".into(),
                    kind: DagNodeKind::Glare {
                        glare_type: kind,
                        threshold: 0.5,
                        mix,
                        size: 1,
                        streaks,
                        angle_deg: 0.0,
                        iterations: 1,
                        sun_x: 0.5,
                        sun_y: 0.5,
                    },
                },
            ],
            links: vec![link("src", "image", "gl", "image")],
        };
        let mut inputs = BTreeMap::new();
        inputs.insert(
            AovChannel::Combined,
            gray(9, 1, &[0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0]),
        );
        // FogGlow glare-only: blur radius 4 spreads impulse to the edges.
        let fog = glare_dag(GlareType::FogGlow, -1.0, 1);
        let out = fog
            .evaluate_output("gl", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert!(out.data[0] > 0.05, "fog glow reaches edge: {}", out.data[0]);
        // A radius-4 window covers the whole 9px row, so the glow is
        // uniform (1/9 per pixel) — still proves full-row spread.
        assert!(
            (out.data[4 * 4] - out.data[0]).abs() < 1e-6,
            "uniform glow: center {} edge {}",
            out.data[4 * 4],
            out.data[0]
        );
        // Mix=+1 returns the original impulse exactly.
        let orig = glare_dag(GlareType::FogGlow, 1.0, 1);
        let out = orig
            .evaluate_output("gl", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert_eq!(out.data[4 * 4], 1.0);
        assert_eq!(out.data[0], 0.0);
        // Streaks along 0 degrees smear the impulse sideways.
        let streak = glare_dag(GlareType::Streaks, -1.0, 1);
        let out = streak
            .evaluate_output("gl", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert!(out.data[5 * 4] > 0.01, "streak neighbor: {}", out.data[5 * 4]);

        // SunBeams: the sun pixel itself stays saturated in glare-only mode.
        let mut inputs5 = BTreeMap::new();
        let mut impulse = vec![0.0f32; 25];
        impulse[12] = 1.0;
        inputs5.insert(AovChannel::Combined, gray(5, 5, &impulse));
        let sun = glare_dag(GlareType::SunBeams, -1.0, 1);
        let out = sun
            .evaluate_output("gl", "image", &inputs5)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert!((out.data[(2 * 5 + 2) * 4] - 1.0).abs() < 1e-6, "sun center saturated");
    }

    /// K-CMP3.3: uniform bokeh kernel spreads the impulse in thirds;
    /// defocus is identity at focus depth and a 5x5 gather (0.2) far
    /// from focus; vector blur smears the impulse along velocity.
    #[test]
    fn dag_bokeh_defocus_vector_analytic() {
        // BokehBlur with a uniform 3x1 kernel image (via Specular AOV).
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(5, 1, &[0.0, 0.0, 1.0, 0.0, 0.0]));
        inputs.insert(AovChannel::Specular, gray(3, 1, &[0.5, 0.5, 0.5]));
        let dag = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                aov_node("kern", AovChannel::Specular),
                DagNode {
                    id: "bb".into(),
                    kind: DagNodeKind::BokehBlur,
                },
            ],
            links: vec![
                link("src", "image", "bb", "image"),
                link("kern", "image", "bb", "bokeh"),
            ],
        };
        let out = dag
            .evaluate_output("bb", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        for x in 1..4 {
            assert!((out.data[x * 4] - 1.0 / 3.0).abs() < 1e-6, "bokeh x={x}: {}", out.data[x * 4]);
        }
        assert_eq!(out.data[0], 0.0);

        // Defocus: in-focus identity, far-from-focus 5x1 gather = 0.2.
        let defocus_dag = |depth: f32| {
            let mut inputs = BTreeMap::new();
            inputs.insert(AovChannel::Combined, gray(5, 1, &[0.0, 0.0, 1.0, 0.0, 0.0]));
            inputs.insert(AovChannel::Depth, gray(5, 1, &[depth; 5]));
            let dag = CompositorDag {
                nodes: vec![
                    aov_node("src", AovChannel::Combined),
                    aov_node("z", AovChannel::Depth),
                    DagNode {
                        id: "df".into(),
                        kind: DagNodeKind::Defocus {
                            focus_z: 0.5,
                            max_blur: 8.0,
                            scale: 4.0,
                        },
                    },
                ],
                links: vec![
                    link("src", "image", "df", "image"),
                    link("z", "image", "df", "z"),
                ],
            };
            dag.evaluate_output("df", "image", &inputs)
                .unwrap()
                .as_image()
                .unwrap()
                .clone()
        };
        let sharp = defocus_dag(0.5);
        assert_eq!(sharp.data[2 * 4], 1.0);
        assert_eq!(sharp.data[0], 0.0);
        let blurred = defocus_dag(0.0);
        assert!((blurred.data[2 * 4] - 0.2).abs() < 1e-6, "defocus center: {}", blurred.data[2 * 4]);

        // VectorBlur: constant velocity (2,0) with 3 taps -> thirds.
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(5, 1, &[0.0, 0.0, 1.0, 0.0, 0.0]));
        let dag = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                DagNode {
                    id: "vel".into(),
                    kind: DagNodeKind::BlankImage {
                        width: 5,
                        height: 1,
                        color: [2.0, 0.0, 0.0, 1.0],
                    },
                },
                DagNode {
                    id: "vb".into(),
                    kind: DagNodeKind::VectorBlur {
                        samples: 3,
                        scale: 1.0,
                    },
                },
            ],
            links: vec![
                link("src", "image", "vb", "image"),
                link("vel", "image", "vb", "vector"),
            ],
        };
        let out = dag
            .evaluate_output("vb", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        let want = [0.0f32, 1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0, 0.0];
        for x in 0..5 {
            assert!((out.data[x * 4] - want[x]).abs() < 1e-5, "vector x={x}: {}", out.data[x * 4]);
        }
    }

    /// K-CMP3.4 analytic oracles: jump-flood feather ramp, BFS inpaint
    /// midpoint, median despeckle impulse removal, SMAA edge
    /// preservation, Kuwahara quadrant selection, bilateral denoise.
    #[test]
    fn dag_kuwahara_inpaint_despeckle_smaa_feather_analytic() {
        // Feather dilate on alpha step [1,1,0,0,0], width 2:
        // signed distances [+2,+1,-1,-2,-3] -> alpha x2=0.75, x3=0.5.
        let mut step_data = Vec::new();
        for a in [1.0f32, 1.0, 0.0, 0.0, 0.0] {
            step_data.extend_from_slice(&[0.5, 0.5, 0.5, a]);
        }
        let mut inputs = BTreeMap::new();
        inputs.insert(
            AovChannel::Combined,
            FloatImage {
                width: 5,
                height: 1,
                data: step_data,
            },
        );
        let dag = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                DagNode {
                    id: "feather".into(),
                    kind: DagNodeKind::DilateErode {
                        iterations: 1,
                        erode: false,
                        mode: DilateErodeMode::Feather,
                        distance: 2.0,
                    },
                },
            ],
            links: vec![link("src", "image", "feather", "image")],
        };
        let out = dag
            .evaluate_output("feather", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert!((out.data[2 * 4 + 3] - 0.75).abs() < 1e-6, "feather x2 alpha: {}", out.data[2 * 4 + 3]);
        assert!((out.data[3 * 4 + 3] - 0.5).abs() < 1e-6, "feather x3 alpha: {}", out.data[3 * 4 + 3]);

        // Inpaint: [1, hole, 0] fills the hole with the neighbor mean 0.5.
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(3, 1, &[1.0, 5.0, 0.0]));
        inputs.insert(AovChannel::Specular, gray(3, 1, &[0.0, 1.0, 0.0]));
        let dag = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                aov_node("mask", AovChannel::Specular),
                DagNode {
                    id: "inp".into(),
                    kind: DagNodeKind::Inpaint,
                },
            ],
            links: vec![
                link("src", "image", "inp", "image"),
                link("mask", "image", "inp", "mask"),
            ],
        };
        let out = dag
            .evaluate_output("inp", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert!((out.data[4] - 0.5).abs() < 1e-6, "inpaint center: {}", out.data[4]);

        // Despeckle: 3x3 median removes the center impulse.
        let mut inputs = BTreeMap::new();
        inputs.insert(
            AovChannel::Combined,
            gray(3, 3, &[0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0]),
        );
        let dag = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                DagNode {
                    id: "des".into(),
                    kind: DagNodeKind::Despeckle,
                },
            ],
            links: vec![link("src", "image", "des", "image")],
        };
        let out = dag
            .evaluate_output("des", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert_eq!(out.data[(1 * 3 + 1) * 4], 0.0, "despeckle removes impulse");

        // SMAA stand-in preserves a hard step edge (no cross-edge bleed).
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(4, 1, &[0.0, 0.0, 1.0, 1.0]));
        let dag = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                DagNode {
                    id: "aa".into(),
                    kind: DagNodeKind::AntiAliasing { threshold: 0.1 },
                },
            ],
            links: vec![link("src", "image", "aa", "image")],
        };
        let out = dag
            .evaluate_output("aa", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert!(out.data[1 * 4] < 0.2, "smaa left of edge: {}", out.data[1 * 4]);
        assert!(out.data[2 * 4] > 0.8, "smaa right of edge: {}", out.data[2 * 4]);

        // Kuwahara classic picks the low-variance NW quadrant (mean 0.25).
        let mut inputs = BTreeMap::new();
        inputs.insert(
            AovChannel::Combined,
            gray(3, 3, &[0.0, 0.0, 9.0, 0.0, 1.0, 9.0, 9.0, 9.0, 9.0]),
        );
        let dag = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                DagNode {
                    id: "kuw".into(),
                    kind: DagNodeKind::Kuwahara {
                        mode: KuwaharaMode::Classic,
                        radius: 1,
                    },
                },
            ],
            links: vec![link("src", "image", "kuw", "image")],
        };
        let out = dag
            .evaluate_output("kuw", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert!((out.data[(1 * 3 + 1) * 4] - 0.25).abs() < 1e-6, "kuwahara center: {}", out.data[(1 * 3 + 1) * 4]);

        // Denoise (bilateral v1) preserves the ramp center above box blur.
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(3, 1, &[0.0, 0.5, 0.9]));
        let dag = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                DagNode {
                    id: "den".into(),
                    kind: DagNodeKind::Denoise {
                        sigma_color: 0.1,
                        sigma_space: 1.0,
                    },
                },
            ],
            links: vec![link("src", "image", "den", "image")],
        };
        let out = dag
            .evaluate_output("den", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert!(out.data[4] > 0.49, "denoise center preserved: {}", out.data[4]);
    }

    /// K-CMP4.1 pin-exact oracles: Blender LGG (0.1, legacy would give
    /// 0.7), ASC-CDL (1.1), whitepoint identity, color correction
    /// shadow offset, exposure, levels stats, normalize, both tonemaps.
    #[test]
    fn dag_grade_family_analytic_4() {
        let cb_node = |id: &str,
                       mode: ColorBalanceMode,
                       lift: [f32; 3],
                       gamma: [f32; 3],
                       gain: [f32; 3],
                       offset: [f32; 3],
                       power: [f32; 3],
                       slope: [f32; 3]|
         -> DagNode {
            DagNode {
                id: id.to_string(),
                kind: DagNodeKind::ColorBalance {
                    lift,
                    gamma,
                    gain,
                    mode,
                    offset,
                    power,
                    slope,
                    factor: 1.0,
                    input_temperature: 6500.0,
                    input_tint: 10.0,
                    output_temperature: 6500.0,
                    output_tint: 10.0,
                },
            }
        };
        let run1 = |node: DagNode, img: FloatImage| -> FloatImage {
            let mut inputs = BTreeMap::new();
            inputs.insert(AovChannel::Combined, img);
            let id = node.id.clone();
            let dag = CompositorDag {
                nodes: vec![aov_node("src", AovChannel::Combined), node],
                links: vec![link("src", "image", &id, "image")],
            };
            dag.evaluate_output(&id, "image", &inputs)
                .unwrap()
                .as_image()
                .unwrap()
                .clone()
        };
        // Blender LGG: lift_balanced = (0.5-1)*(2-0.2)+1 = 0.1; gain 1; pow 1.
        let out = run1(
            cb_node(
                "cb",
                ColorBalanceMode::LiftGammaGain,
                [0.2; 3],
                [1.0; 3],
                [1.0; 3],
                [0.0; 3],
                [1.0; 3],
                [1.0; 3],
            ),
            gray(1, 1, &[0.5]),
        );
        assert!((out.data[0] - 0.1).abs() < 1e-6, "blender lgg: {}", out.data[0]);
        // ASC-CDL: (0.5*2 + 0.1)^1 = 1.1.
        let out = run1(
            cb_node(
                "cb",
                ColorBalanceMode::AscCdl,
                [0.0; 3],
                [1.0; 3],
                [1.0; 3],
                [0.1; 3],
                [1.0; 3],
                [2.0; 3],
            ),
            gray(1, 1, &[0.5]),
        );
        assert!((out.data[0] - 1.1).abs() < 1e-6, "asc cdl: {}", out.data[0]);
        // Whitepoint identity (in == out) leaves pixels unchanged.
        let img = FloatImage {
            width: 1,
            height: 1,
            data: vec![0.2, 0.4, 0.6, 1.0],
        };
        let out = run1(
            cb_node(
                "cb",
                ColorBalanceMode::Whitepoint,
                [0.0; 3],
                [1.0; 3],
                [1.0; 3],
                [0.0; 3],
                [1.0; 3],
                [1.0; 3],
            ),
            img.clone(),
        );
        for ch in 0..3 {
            assert!((out.data[ch] - img.data[ch]).abs() < 1e-4, "whitepoint identity ch{ch}");
        }

        // ColorCorrection: mean level 0.1 lands fully in shadows at the
        // 0.2 start (margin edge); shadows offset +0.2 -> 0.3.
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(1, 1, &[0.1]));
        let dag = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                DagNode {
                    id: "cc".into(),
                    kind: DagNodeKind::ColorCorrection {
                        master: ColorCorrectionBand::default(),
                        highlights: ColorCorrectionBand::default(),
                        midtones: ColorCorrectionBand::default(),
                        shadows: ColorCorrectionBand {
                            offset: 0.2,
                            ..ColorCorrectionBand::default()
                        },
                        start_midtones: 0.2,
                        end_midtones: 0.7,
                        apply_red: true,
                        apply_green: true,
                        apply_blue: true,
                        mask: 1.0,
                    },
                },
            ],
            links: vec![link("src", "image", "cc", "image")],
        };
        let out = dag
            .evaluate_output("cc", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert!((out.data[0] - 0.3).abs() < 1e-6, "cc shadows offset: {}", out.data[0]);

        // Exposure +1 stop doubles RGB.
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(1, 1, &[0.25]));
        let dag = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                DagNode {
                    id: "exp".into(),
                    kind: DagNodeKind::Exposure { exposure: 1.0 },
                },
            ],
            links: vec![link("src", "image", "exp", "image")],
        };
        let out = dag
            .evaluate_output("exp", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert!((out.data[0] - 0.5).abs() < 1e-6, "exposure: {}", out.data[0]);

        // Levels stats on Red for [0, 0.5, 1]: mean .5 std sqrt(1/6).
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(3, 1, &[0.0, 0.5, 1.0]));
        let dag = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                DagNode {
                    id: "lev".into(),
                    kind: DagNodeKind::Levels {
                        channel: LevelsChannel::Red,
                    },
                },
            ],
            links: vec![link("src", "image", "lev", "image")],
        };
        let all = dag.evaluate(&inputs).unwrap();
        let getf = |k: &str| match all.get(k).unwrap() {
            DagValue::Float(v) => *v,
            other => panic!("{k} not float: {other:?}"),
        };
        assert!((getf("lev.mean") - 0.5).abs() < 1e-6);
        assert!((getf("lev.standard_deviation") - (1.0f32 / 6.0).sqrt()).abs() < 1e-6);
        assert_eq!(getf("lev.minimum"), 0.0);
        assert_eq!(getf("lev.maximum"), 1.0);

        // Normalize stretches [0.25, 0.75] to [0, 1].
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(2, 1, &[0.25, 0.75]));
        let dag = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                DagNode {
                    id: "nrm".into(),
                    kind: DagNodeKind::Normalize,
                },
            ],
            links: vec![link("src", "image", "nrm", "image")],
        };
        let out = dag
            .evaluate_output("nrm", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert_eq!(out.data[0], 0.0);
        assert!((out.data[4] - 1.0).abs() < 1e-6);

        // ToneMap RhSimple on uniform 0.18 (key 0.18): 0.18/1.18.
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(1, 1, &[0.18]));
        let dag = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                DagNode {
                    id: "tm".into(),
                    kind: DagNodeKind::ToneMap {
                        tone_type: ToneMapType::RhSimple,
                        key: 0.18,
                        balance: 1.0,
                        gamma: 1.0,
                        intensity: 0.0,
                        contrast: 0.0,
                        light_adaptation: 0.0,
                        chromatic_adaptation: 0.0,
                    },
                },
            ],
            links: vec![link("src", "image", "tm", "image")],
        };
        let out = dag
            .evaluate_output("tm", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert!((out.data[0] - 0.18 / 1.18).abs() < 1e-5, "rh simple: {}", out.data[0]);

        // Photoreceptor defaults on uniform 0.5: 0.5/(0.5+0.5) = 0.5.
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(1, 1, &[0.5]));
        let dag = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                DagNode {
                    id: "tm".into(),
                    kind: DagNodeKind::ToneMap {
                        tone_type: ToneMapType::Photoreceptor,
                        key: 0.18,
                        balance: 1.0,
                        gamma: 1.0,
                        intensity: 0.0,
                        contrast: 0.0,
                        light_adaptation: 0.0,
                        chromatic_adaptation: 0.0,
                    },
                },
            ],
            links: vec![link("src", "image", "tm", "image")],
        };
        let out = dag
            .evaluate_output("tm", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert!((out.data[0] - 0.5).abs() < 1e-6, "photoreceptor: {}", out.data[0]);
    }

    /// K-CMP4.2 pin-semantics oracles for HueCorrect / HSV / RGB Curves.
    #[test]
    fn dag_hue_hsv_curves_analytic_4() {
        let solid = |rgb: [f32; 3]| FloatImage {
            width: 1,
            height: 1,
            data: vec![rgb[0], rgb[1], rgb[2], 1.0],
        };
        let run = |node: DagNode, img: FloatImage| -> FloatImage {
            let mut inputs = BTreeMap::new();
            inputs.insert(AovChannel::Combined, img);
            let id = node.id.clone();
            let dag = CompositorDag {
                nodes: vec![aov_node("src", AovChannel::Combined), node],
                links: vec![link("src", "image", &id, "image")],
            };
            dag.evaluate_output(&id, "image", &inputs)
                .unwrap()
                .as_image()
                .unwrap()
                .clone()
        };
        // HueCorrect on pure red: h += 0.75-0.5 = 0.25; s *= 0.25*2 = 0.5;
        // v *= 0.5*2 = 1 -> hsv(0.25, 0.5, 1) = (0.75, 1, 0.5).
        let out = run(
            DagNode {
                id: "hc".into(),
                kind: DagNodeKind::HueCorrect {
                    hue_curve: vec![[0.0, 0.75], [1.0, 0.75]],
                    saturation_curve: vec![[0.0, 0.25], [1.0, 0.25]],
                    value_curve: vec![[0.0, 0.5], [1.0, 0.5]],
                    factor: 1.0,
                },
            },
            solid([1.0, 0.0, 0.0]),
        );
        assert!((out.data[0] - 0.75).abs() < 1e-5, "hc r: {}", out.data[0]);
        assert!((out.data[1] - 1.0).abs() < 1e-5, "hc g: {}", out.data[1]);
        assert!((out.data[2] - 0.5).abs() < 1e-5, "hc b: {}", out.data[2]);

        // HSV: red shifted +1/3 turn, saturation halved -> (0.5, 1, 0.5).
        let out = run(
            DagNode {
                id: "hsv".into(),
                kind: DagNodeKind::Hsv {
                    hue: 1.0 / 3.0,
                    saturation: 0.5,
                    value: 1.0,
                    factor: 1.0,
                },
            },
            solid([1.0, 0.0, 0.0]),
        );
        assert!((out.data[0] - 0.5).abs() < 1e-5, "hsv r: {}", out.data[0]);
        assert!((out.data[1] - 1.0).abs() < 1e-5, "hsv g: {}", out.data[1]);
        assert!((out.data[2] - 0.5).abs() < 1e-5, "hsv b: {}", out.data[2]);

        // RGB Curves: red curve knot (0.5 -> 0.75) passes through exactly.
        let out = run(
            DagNode {
                id: "rc".into(),
                kind: DagNodeKind::RgbCurves {
                    master: vec![],
                    red: vec![[0.0, 0.0], [0.5, 0.75], [1.0, 1.0]],
                    green: vec![],
                    blue: vec![],
                    black_level: 0.0,
                    white_level: 1.0,
                },
            },
            solid([0.5, 0.5, 0.5]),
        );
        assert!((out.data[0] - 0.75).abs() < 1e-6, "rc r: {}", out.data[0]);
        assert!((out.data[1] - 0.5).abs() < 1e-6, "rc g identity: {}", out.data[1]);
    }

    /// K-CMP4.3 analytic oracles: premultiplied alpha-over, alpha
    /// convert round-trip, set-alpha/invert/bw, combine/separate,
    /// OCIO conversion via the render-cpu owner, display Raw identity,
    /// and Normal packing.
    #[test]
    fn dag_alpha_convert_combine_ocio_analytic_4() {
        let solid = |px: [f32; 4]| FloatImage {
            width: 1,
            height: 1,
            data: px.to_vec(),
        };
        let run2 = |node: DagNode, bg: FloatImage, fg: FloatImage, fg_ch: AovChannel| -> FloatImage {
            let mut inputs = BTreeMap::new();
            inputs.insert(AovChannel::Combined, bg);
            inputs.insert(fg_ch, fg);
            let id = node.id.clone();
            let src_id = if matches!(node.kind, DagNodeKind::AlphaOver { .. }) {
                "bg"
            } else {
                "src"
            };
            let dag = CompositorDag {
                nodes: vec![aov_node("src", AovChannel::Combined), aov_node("bg", AovChannel::Combined), aov_node("fg", fg_ch), node],
                links: vec![
                    link(src_id, "image", &id, "background"),
                    link("fg", "image", &id, "foreground"),
                ],
            };
            dag.evaluate_output(&id, "image", &inputs)
                .unwrap()
                .as_image()
                .unwrap()
                .clone()
        };
        // AlphaOver premultiplied: fg (0.5,0,0,0.5) over bg (0,0,1,1).
        let out = run2(
            DagNode {
                id: "ao".into(),
                kind: DagNodeKind::AlphaOver {
                    mode: AlphaOverMode::Premultiplied,
                    factor: 1.0,
                },
            },
            solid([0.0, 0.0, 1.0, 1.0]),
            solid([0.5, 0.0, 0.0, 0.5]),
            AovChannel::Specular,
        );
        assert!((out.data[0] - 0.5).abs() < 1e-6, "ao r: {}", out.data[0]);
        assert!((out.data[2] - 0.5).abs() < 1e-6, "ao b: {}", out.data[2]);
        assert!((out.data[3] - 1.0).abs() < 1e-6, "ao a: {}", out.data[3]);

        let run1 = |node: DagNode, img: FloatImage| -> FloatImage {
            let mut inputs = BTreeMap::new();
            inputs.insert(AovChannel::Combined, img);
            let id = node.id.clone();
            let dag = CompositorDag {
                nodes: vec![aov_node("src", AovChannel::Combined), node],
                links: vec![link("src", "image", &id, "image")],
            };
            dag.evaluate_output(&id, "image", &inputs)
                .unwrap()
                .as_image()
                .unwrap()
                .clone()
        };
        // AlphaConvert straight -> premul: (1,0,0,0.5) -> (0.5,0,0,0.5).
        let out = run1(
            DagNode {
                id: "ac".into(),
                kind: DagNodeKind::AlphaConvert { premultiply: true },
            },
            solid([1.0, 0.0, 0.0, 0.5]),
        );
        assert!((out.data[0] - 0.5).abs() < 1e-6 && out.data[3] == 0.5);
        // Invert all channels.
        let out = run1(
            DagNode {
                id: "inv".into(),
                kind: DagNodeKind::Invert,
            },
            solid([0.25, 0.5, 0.75, 1.0]),
        );
        assert_eq!(out.data, vec![0.75, 0.5, 0.25, 0.0]);
        // RgbToBw on pure red -> Rec709 luma on RGB.
        let out = run1(
            DagNode {
                id: "bw".into(),
                kind: DagNodeKind::RgbToBw,
            },
            solid([1.0, 0.0, 0.0, 1.0]),
        );
        assert!((out.data[0] - 0.2126).abs() < 1e-6, "bw: {}", out.data[0]);
        assert_eq!(out.data[3], 1.0);

        // SetAlpha from a Specular alpha image (R = 0.75).
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, solid([0.2, 0.2, 0.2, 1.0]));
        inputs.insert(AovChannel::Specular, solid([0.75, 0.0, 0.0, 1.0]));
        let dag = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                aov_node("alpha", AovChannel::Specular),
                DagNode {
                    id: "sa".into(),
                    kind: DagNodeKind::SetAlpha,
                },
            ],
            links: vec![
                link("src", "image", "sa", "image"),
                link("alpha", "image", "sa", "alpha"),
            ],
        };
        let out = dag
            .evaluate_output("sa", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert!((out.data[3] - 0.75).abs() < 1e-6, "set alpha: {}", out.data[3]);

        // CombineColor HSVA (0,1,1,1) -> red; SeparateColor splits it back.
        let dag = CompositorDag {
            nodes: vec![
                DagNode {
                    id: "comb".into(),
                    kind: DagNodeKind::CombineColor {
                        mode: CombineMode::Hsva,
                        values: [0.0, 1.0, 1.0, 1.0],
                    },
                },
                DagNode {
                    id: "sep".into(),
                    kind: DagNodeKind::SeparateColor {
                        mode: CombineMode::Hsva,
                    },
                },
            ],
            links: vec![link("comb", "color", "sep", "color")],
        };
        let inputs = BTreeMap::new();
        let all = dag.evaluate(&inputs).unwrap();
        assert_eq!(all.get("comb.color").unwrap(), &DagValue::Color([1.0, 0.0, 0.0, 1.0]));
        assert_eq!(all.get("sep.h").unwrap(), &DagValue::Float(0.0));
        assert_eq!(all.get("sep.s").unwrap(), &DagValue::Float(1.0));
        assert_eq!(all.get("sep.v").unwrap(), &DagValue::Float(1.0));

        // ConvertColorSpace linear -> srgb_texture (gamma 2.2 inverse).
        let out = run1(
            DagNode {
                id: "ccs".into(),
                kind: DagNodeKind::ConvertColorSpace {
                    from: "linear".to_string(),
                    to: "srgb_texture".to_string(),
                    config_yaml: String::new(),
                },
            },
            solid([0.5, 0.5, 0.5, 1.0]),
        );
        let want = 0.5f64.powf(1.0 / 2.2) as f32;
        assert!((out.data[0] - want).abs() < 1e-5, "ccs {} != {want}", out.data[0]);

        // ConvertToDisplay Raw is the identity view.
        let out = run1(
            DagNode {
                id: "ctd".into(),
                kind: DagNodeKind::ConvertToDisplay {
                    view: "Raw".to_string(),
                    display: "sRGB".to_string(),
                },
            },
            solid([0.25, 0.5, 0.75, 1.0]),
        );
        assert_eq!(out.data, vec![0.25, 0.5, 0.75, 1.0]);

        // Normal packs scalar XYZ into a Color.
        let dag = CompositorDag {
            nodes: vec![
                DagNode {
                    id: "x".into(),
                    kind: DagNodeKind::ValueInput { value: 0.1 },
                },
                DagNode {
                    id: "y".into(),
                    kind: DagNodeKind::ValueInput { value: 0.2 },
                },
                DagNode {
                    id: "z".into(),
                    kind: DagNodeKind::ValueInput { value: 0.3 },
                },
                DagNode {
                    id: "nrm".into(),
                    kind: DagNodeKind::Normal,
                },
            ],
            links: vec![
                link("x", "value", "nrm", "x"),
                link("y", "value", "nrm", "y"),
                link("z", "value", "nrm", "z"),
            ],
        };
        let inputs = BTreeMap::new();
        let all = dag.evaluate(&inputs).unwrap();
        assert_eq!(
            all.get("nrm.color").unwrap(),
            &DagValue::Color([0.1, 0.2, 0.3, 1.0])
        );
    }

    /// K-CMP5.1 analytic oracles for geometric masks, the double-edge
    /// band, and the jump-flood signed distance field.
    #[test]
    fn dag_masks_and_sdf_analytic_5() {
        let mask_node = |kind: DagNodeKind| DagNode {
            id: "m".into(),
            kind,
        };
        let run1 = |node: DagNode, img: FloatImage| -> FloatImage {
            let mut inputs = BTreeMap::new();
            inputs.insert(AovChannel::Combined, img);
            let dag = CompositorDag {
                nodes: vec![aov_node("src", AovChannel::Combined), node.clone()],
                links: vec![link("src", "image", &node.id, "image")],
            };
            dag.evaluate_output(&node.id, "image", &inputs)
                .unwrap()
                .as_image()
                .unwrap()
                .clone()
        };
        // BoxMask 5x5, fraction 0.4 centered: half-extent 1px.
        let _ = mask_node(DagNodeKind::DoubleEdgeMask);
        let dag = CompositorDag {
            nodes: vec![DagNode {
                id: "box".into(),
                kind: DagNodeKind::BoxMask {
                    width: 0.4,
                    height: 0.4,
                    x: 0.5,
                    y: 0.5,
                    rotation_deg: 0.0,
                    image_width: 5,
                    image_height: 5,
                },
            }],
            links: vec![],
        };
        let inputs = BTreeMap::new();
        let out = dag
            .evaluate_output("box", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert_eq!(out.data[(2 * 5 + 2) * 4], 1.0, "box center inside");
        assert_eq!(out.data[(1 * 5 + 2) * 4], 1.0, "box edge-mid inside");
        assert_eq!(out.data[0], 0.0, "box corner outside");

        // EllipseMask same geometry: center and edge-midpoint inside.
        let dag = CompositorDag {
            nodes: vec![DagNode {
                id: "ell".into(),
                kind: DagNodeKind::EllipseMask {
                    width: 0.4,
                    height: 0.4,
                    x: 0.5,
                    y: 0.5,
                    rotation_deg: 0.0,
                    image_width: 5,
                    image_height: 5,
                },
            }],
            links: vec![],
        };
        let out = dag
            .evaluate_output("ell", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert_eq!(out.data[(2 * 5 + 2) * 4], 1.0, "ellipse center inside");
        assert_eq!(out.data[(1 * 5 + 2) * 4], 1.0, "ellipse edge-mid inside");
        assert_eq!(out.data[0], 0.0, "ellipse corner outside");

        // DoubleEdgeMask band: outer - inner clamped.
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(3, 1, &[1.0, 1.0, 1.0]));
        inputs.insert(AovChannel::Specular, gray(3, 1, &[0.0, 1.0, 0.0]));
        let dag = CompositorDag {
            nodes: vec![
                aov_node("outer", AovChannel::Combined),
                aov_node("inner", AovChannel::Specular),
                DagNode {
                    id: "de".into(),
                    kind: DagNodeKind::DoubleEdgeMask,
                },
            ],
            links: vec![
                link("inner", "image", "de", "inner_mask"),
                link("outer", "image", "de", "outer_mask"),
            ],
        };
        let out = dag
            .evaluate_output("de", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert_eq!(out.data[0], 1.0);
        assert_eq!(out.data[4], 0.0);
        assert_eq!(out.data[8], 1.0);

        // MaskToSdf signed distances on [1,1,0,0,0].
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(5, 1, &[1.0, 1.0, 0.0, 0.0, 0.0]));
        let dag = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                DagNode {
                    id: "sdf".into(),
                    kind: DagNodeKind::MaskToSdf,
                },
            ],
            links: vec![link("src", "image", "sdf", "mask")],
        };
        let out = dag
            .evaluate_output("sdf", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert!((out.data[1 * 4] - 1.0).abs() < 1e-6, "sdf fg +1: {}", out.data[1 * 4]);
        assert!((out.data[2 * 4] + 1.0).abs() < 1e-6, "sdf bg -1: {}", out.data[2 * 4]);
    }

    /// K-CMP5.2 analytic oracles for the keying suite (documented v1
    /// semantics; advanced Keying despill is checked directionally).
    #[test]
    fn dag_keying_suite_analytic_5() {
        let run1 = |node: DagNode, img: FloatImage| -> FloatImage {
            let mut inputs = BTreeMap::new();
            inputs.insert(AovChannel::Combined, img);
            let id = node.id.clone();
            let dag = CompositorDag {
                nodes: vec![aov_node("src", AovChannel::Combined), node],
                links: vec![link("src", "image", &id, "image")],
            };
            dag.evaluate_output(&id, "image", &inputs)
                .unwrap()
                .as_image()
                .unwrap()
                .clone()
        };
        let px2 = |r: f32, g: f32, b: f32, r2: f32, g2: f32, b2: f32| -> FloatImage {
            FloatImage {
                width: 2,
                height: 1,
                data: vec![r, g, b, 1.0, r2, g2, b2, 1.0],
            }
        };
        // ChromaKey: key-green pixel transparent, red pixel opaque.
        let out = run1(
            DagNode {
                id: "ck".into(),
                kind: DagNodeKind::ChromaKey {
                    key_color: [0.0, 1.0, 0.0],
                    threshold: 0.4,
                    smoothness: 0.1,
                },
            },
            px2(0.0, 1.0, 0.0, 1.0, 0.0, 0.0),
        );
        assert_eq!(out.data[3], 0.0, "chroma key pixel transparent");
        assert_eq!(out.data[7], 1.0, "chroma red opaque");
        assert_eq!(out.data[4], 1.0, "chroma red premul preserved");

        // Keying: near-key green is mostly removed; far red kept.
        let out = run1(
            DagNode {
                id: "key".into(),
                kind: DagNodeKind::Keying {
                    key_color: [0.0, 1.0, 0.0],
                    clip_black: 0.05,
                    clip_white: 0.5,
                    despill_strength: 1.0,
                    dilate: 0,
                    feather_radius: 0,
                    preblur_radius: 0,
                },
            },
            px2(0.1, 0.9, 0.1, 1.0, 0.0, 0.0),
        );
        assert!(out.data[3] < 0.1, "keying near-key alpha: {}", out.data[3]);
        assert_eq!(out.data[7], 1.0, "keying far alpha");

        // ChannelKey on Red with low/high 0.25/0.75 over [0, 0.5, 1].
        let out = run1(
            DagNode {
                id: "chk".into(),
                kind: DagNodeKind::ChannelKey {
                    channel: KeyChannel::Red,
                    low: 0.25,
                    high: 0.75,
                },
            },
            gray(3, 1, &[0.0, 0.5, 1.0]),
        );
        assert_eq!(out.data[3], 0.0);
        assert!((out.data[7] - 0.5).abs() < 1e-6, "channel mid alpha: {}", out.data[7]);
        assert_eq!(out.data[11], 1.0);

        // LuminanceKey same range on gray ramp.
        let out = run1(
            DagNode {
                id: "lk".into(),
                kind: DagNodeKind::LuminanceKey {
                    low: 0.25,
                    high: 0.75,
                },
            },
            gray(3, 1, &[0.0, 0.5, 1.0]),
        );
        assert!((out.data[7] - 0.5).abs() < 1e-6, "luma mid alpha: {}", out.data[7]);

        // DifferenceKey: identical -> 0 alpha; opposite -> 1 alpha.
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(2, 1, &[0.25, 0.75]));
        inputs.insert(AovChannel::Specular, gray(2, 1, &[0.25, 0.0]));
        let dag = CompositorDag {
            nodes: vec![
                aov_node("a", AovChannel::Combined),
                aov_node("b", AovChannel::Specular),
                DagNode {
                    id: "dk".into(),
                    kind: DagNodeKind::DifferenceKey {
                        low: 0.05,
                        high: 0.5,
                    },
                },
            ],
            links: vec![
                link("a", "image", "dk", "image_a"),
                link("b", "image", "dk", "image_b"),
            ],
        };
        let out = dag
            .evaluate_output("dk", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert_eq!(out.data[3], 0.0, "identical pixels keyed out");
        assert_eq!(out.data[7], 1.0, "different pixels keyed in");

        // ColorSpill pulls green down to the other channels' max.
        let out = run1(
            DagNode {
                id: "sp".into(),
                kind: DagNodeKind::ColorSpill {
                    key_color: [0.0, 1.0, 0.0],
                    balance: 0.0,
                    strength: 1.0,
                },
            },
            FloatImage {
                width: 1,
                height: 1,
                data: vec![0.2, 0.9, 0.2, 1.0],
            },
        );
        assert!((out.data[1] - 0.2).abs() < 1e-6, "despilled g: {}", out.data[1]);

        // DistanceKey: red key, red pixel alpha 0, blue pixel alpha 1.
        let out = run1(
            DagNode {
                id: "dist".into(),
                kind: DagNodeKind::DistanceKey {
                    key_color: [1.0, 0.0, 0.0],
                    low: 0.0,
                    high: 1.0,
                },
            },
            px2(1.0, 0.0, 0.0, 0.0, 0.0, 1.0),
        );
        assert_eq!(out.data[3], 0.0);
        // RMS distance red->blue = sqrt(2/3) ~ 0.816; smoothstep(0,1,that).
        let t = (2.0f32 / 3.0).sqrt();
        let want_a = t * t * (3.0 - 2.0 * t);
        assert!((out.data[7] - want_a).abs() < 1e-6, "distance alpha: {}", out.data[7]);

        // KeyingScreen: key color maps to 0, far color to 1 (gray matte).
        let out = run1(
            DagNode {
                id: "ks".into(),
                kind: DagNodeKind::KeyingScreen {
                    key_color: [0.0, 1.0, 0.0],
                },
            },
            px2(0.0, 1.0, 0.0, 1.0, 0.0, 0.0),
        );
        assert_eq!(out.data[0], 0.0);
        assert_eq!(out.data[4], 1.0);
    }

    /// K-CMP5.3: MurmurHash determinism, numeric + name Cryptomatte
    /// picking, empty-selection black matte, and IDMask rounding.
    #[test]
    fn dag_cryptomatte_idmask_analytic_5() {
        use crate::compositor::algos::murmur3_x64_128;
        assert_eq!(murmur3_x64_128(b"", 0), (0, 0));
        let hero = cryptomatte_name_to_float("Hero");
        assert_eq!(hero, cryptomatte_name_to_float("Hero"), "deterministic");
        assert_ne!(hero, cryptomatte_name_to_float("Sidekick"), "names differ");
        assert!(hero.is_finite());

        let run1 = |node: DagNode, img: FloatImage| -> FloatImage {
            let mut inputs = BTreeMap::new();
            inputs.insert(AovChannel::Combined, img);
            let id = node.id.clone();
            let dag = CompositorDag {
                nodes: vec![aov_node("src", AovChannel::Combined), node],
                links: vec![link("src", "image", &id, "image")],
            };
            dag.evaluate_output(&id, "image", &inputs)
                .unwrap()
                .as_image()
                .unwrap()
                .clone()
        };
        // Numeric id pick on rank channels [0.5, 0.25] -> [1, 0].
        let out = run1(
            DagNode {
                id: "cm".into(),
                kind: DagNodeKind::Cryptomatte {
                    names: vec![],
                    ids: vec![0.5],
                    tolerance: 0.0,
                },
            },
            gray(2, 1, &[0.5, 0.25]),
        );
        assert_eq!(out.data[0], 1.0);
        assert_eq!(out.data[4], 0.0);

        // Name pick round-trips through our own hash encoding.
        let img = FloatImage {
            width: 2,
            height: 1,
            data: vec![hero, 0.0, 0.0, 1.0, 0.25, 0.0, 0.0, 1.0],
        };
        let out = run1(
            DagNode {
                id: "cm".into(),
                kind: DagNodeKind::Cryptomatte {
                    names: vec!["Hero".to_string()],
                    ids: vec![],
                    tolerance: 0.0,
                },
            },
            img,
        );
        assert_eq!(out.data[0], 1.0);
        assert_eq!(out.data[4], 0.0);

        // Empty selection -> all-black matte (Blender behavior).
        let out = run1(
            DagNode {
                id: "cm".into(),
                kind: DagNodeKind::Cryptomatte {
                    names: vec![],
                    ids: vec![],
                    tolerance: 0.0,
                },
            },
            gray(1, 1, &[0.5]),
        );
        assert_eq!(out.data[0], 0.0);

        // IDMask index 2 on R [1, 2, 3] -> [0, 1, 0].
        let out = run1(
            DagNode {
                id: "idm".into(),
                kind: DagNodeKind::IdMask { index: 2 },
            },
            gray(3, 1, &[1.0, 2.0, 3.0]),
        );
        assert_eq!(out.data[0], 0.0);
        assert_eq!(out.data[4], 1.0);
        assert_eq!(out.data[8], 0.0);
    }

    /// K-CMP6.1 analytic oracles for the 2D geometry family.
    #[test]
    fn dag_transform_family_analytic_6() {
        let run1 = |node: DagNode, img: FloatImage| -> FloatImage {
            let mut inputs = BTreeMap::new();
            inputs.insert(AovChannel::Combined, img);
            let id = node.id.clone();
            let dag = CompositorDag {
                nodes: vec![aov_node("src", AovChannel::Combined), node],
                links: vec![link("src", "image", &id, "image")],
            };
            dag.evaluate_output(&id, "image", &inputs)
                .unwrap()
                .as_image()
                .unwrap()
                .clone()
        };
        // Translate +1x moves the impulse right.
        let out = run1(
            DagNode {
                id: "tr".into(),
                kind: DagNodeKind::Translate { x: 1.0, y: 0.0 },
            },
            gray(3, 1, &[1.0, 0.0, 0.0]),
        );
        // px0 samples outside the source -> fully transparent.
        assert_eq!(out.data, vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
        // Flip X mirrors the row.
        let out = run1(
            DagNode {
                id: "fl".into(),
                kind: DagNodeKind::Flip {
                    axis: FlipAxis::X,
                },
            },
            gray(3, 1, &[1.0, 0.0, 0.0]),
        );
        assert_eq!(out.data[8], 1.0, "flip x impulse at right");
        assert_eq!(out.data[0], 0.0);
        // Rotate 180 about center (1,0) swaps the ends.
        let out = run1(
            DagNode {
                id: "rot".into(),
                kind: DagNodeKind::Rotate { angle_deg: 180.0 },
            },
            gray(3, 1, &[1.0, 0.0, 0.0]),
        );
        assert!((out.data[8] - 1.0).abs() < 1e-5, "rot180 impulse right: {}", out.data[8]);
        assert!(out.data[0].abs() < 1e-5, "rot180 left empty");
        // Scale 2x about center 1.5: dst x=2 samples src 1.75 -> 0.25.
        let out = run1(
            DagNode {
                id: "scl".into(),
                kind: DagNodeKind::Scale {
                    scale_x: 2.0,
                    scale_y: 1.0,
                },
            },
            gray(4, 1, &[0.0, 1.0, 0.0, 0.0]),
        );
        assert!((out.data[2 * 4] - 0.25).abs() < 1e-6, "scale2 x2: {}", out.data[2 * 4]);
        // Crop window (1,0,2x1) of [9,8,7] -> [8,7] at 2x1.
        let out = run1(
            DagNode {
                id: "crp".into(),
                kind: DagNodeKind::Crop {
                    x: 1,
                    y: 0,
                    width: 2,
                    height: 1,
                },
            },
            gray(3, 1, &[9.0, 8.0, 7.0]),
        );
        assert_eq!((out.width, out.height), (2, 1));
        assert_eq!(out.data[0], 8.0);
        assert_eq!(out.data[4], 7.0);
        // Transform with zero motion is the identity.
        let out = run1(
            DagNode {
                id: "tf".into(),
                kind: DagNodeKind::Transform {
                    translate_x: 0.0,
                    translate_y: 0.0,
                    angle_deg: 0.0,
                    scale_x: 1.0,
                    scale_y: 1.0,
                },
            },
            gray(2, 1, &[0.3, 0.7]),
        );
        assert_eq!(out.data, gray(2, 1, &[0.3, 0.7]).data);
    }

    /// K-CMP6.2 analytic oracles for corner pin, displace, lens
    /// distortion and UV remapping.
    #[test]
    fn dag_corner_displace_lens_mapuv_analytic_6() {
        let run1 = |node: DagNode, img: FloatImage| -> FloatImage {
            let mut inputs = BTreeMap::new();
            inputs.insert(AovChannel::Combined, img);
            let id = node.id.clone();
            let dag = CompositorDag {
                nodes: vec![aov_node("src", AovChannel::Combined), node],
                links: vec![link("src", "image", &id, "image")],
            };
            dag.evaluate_output(&id, "image", &inputs)
                .unwrap()
                .as_image()
                .unwrap()
                .clone()
        };
        // CornerPin identity corners reproduce the input exactly.
        let img = gray(3, 3, &[0.0, 0.125, 0.25, 0.375, 0.5, 0.625, 0.75, 0.875, 1.0]);
        let out = run1(
            DagNode {
                id: "cp".into(),
                kind: DagNodeKind::CornerPin {
                    top_left: [0.0, 0.0],
                    top_right: [2.0, 0.0],
                    bottom_right: [2.0, 2.0],
                    bottom_left: [0.0, 2.0],
                },
            },
            img.clone(),
        );
        assert_eq!(out.data, img.data);
        // CornerPin shifted +1x moves the center impulse right.
        let mut impulse = vec![0.0f32; 9];
        impulse[4] = 1.0;
        let out = run1(
            DagNode {
                id: "cp".into(),
                kind: DagNodeKind::CornerPin {
                    top_left: [1.0, 0.0],
                    top_right: [3.0, 0.0],
                    bottom_right: [3.0, 2.0],
                    bottom_left: [1.0, 2.0],
                },
            },
            gray(3, 3, &impulse),
        );
        assert!((out.data[(1 * 3 + 2) * 4] - 1.0).abs() < 1e-5, "pinned impulse right: {}", out.data[(1 * 3 + 2) * 4]);

        // Displace: constant R=1,G=0.5 offset (+1, 0) -> out[x]=src[x+1].
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(3, 1, &[0.0, 1.0, 0.0]));
        inputs.insert(
            AovChannel::Specular,
            FloatImage {
                width: 3,
                height: 1,
                data: vec![1.0, 0.5, 0.0, 1.0, 1.0, 0.5, 0.0, 1.0, 1.0, 0.5, 0.0, 1.0],
            },
        );
        let dag = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                aov_node("disp", AovChannel::Specular),
                DagNode {
                    id: "dis".into(),
                    kind: DagNodeKind::Displace {
                        scale_x: 1.0,
                        scale_y: 1.0,
                    },
                },
            ],
            links: vec![
                link("src", "image", "dis", "image"),
                link("disp", "image", "dis", "displacement"),
            ],
        };
        let out = dag
            .evaluate_output("dis", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert_eq!(out.data[0], 1.0, "displace pulls impulse left in dst");
        assert_eq!(out.data[4], 0.0);

        // LensDistortion: zero distortion is identity; barrel k=0.5
        // pulls the corner sample inward (0 < v < 0.25 at px0).
        let ramp = gray(5, 1, &[0.0, 0.25, 0.5, 0.75, 1.0]);
        let out = run1(
            DagNode {
                id: "lens".into(),
                kind: DagNodeKind::LensDistortion {
                    distortion: 0.0,
                    dispersion: 0.0,
                    fit: false,
                    jitter: 0.0,
                },
            },
            ramp.clone(),
        );
        assert_eq!(out.data, ramp.data);
        let out = run1(
            DagNode {
                id: "lens".into(),
                kind: DagNodeKind::LensDistortion {
                    distortion: 0.5,
                    dispersion: 0.0,
                    fit: false,
                    jitter: 0.0,
                },
            },
            ramp,
        );
        assert!(out.data[0] > 0.05 && out.data[0] < 0.15, "barrel corner: {}", out.data[0]);
        assert_eq!(out.data[2 * 4], 0.5, "lens center unchanged");

        // MapUV: reversed UV row swaps the two source pixels.
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, gray(2, 1, &[0.0, 1.0]));
        inputs.insert(
            AovChannel::Specular,
            FloatImage {
                width: 2,
                height: 1,
                data: vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
            },
        );
        let dag = CompositorDag {
            nodes: vec![
                aov_node("src", AovChannel::Combined),
                aov_node("uv", AovChannel::Specular),
                DagNode {
                    id: "muv".into(),
                    kind: DagNodeKind::MapUv,
                },
            ],
            links: vec![
                link("src", "image", "muv", "image"),
                link("uv", "image", "muv", "uv"),
            ],
        };
        let out = dag
            .evaluate_output("muv", "image", &inputs)
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert_eq!(out.data[0], 1.0);
        assert_eq!(out.data[4], 0.0);
    }

    /// K-CMP6.3 analytic oracles for the tracking-integration nodes.
    #[test]
    fn dag_tracking_family_analytic_6() {
        let run1 = |node: DagNode, img: FloatImage| -> FloatImage {
            let mut inputs = BTreeMap::new();
            inputs.insert(AovChannel::Combined, img);
            let id = node.id.clone();
            let dag = CompositorDag {
                nodes: vec![aov_node("src", AovChannel::Combined), node],
                links: vec![link("src", "image", &id, "image")],
            };
            dag.evaluate_output(&id, "image", &inputs)
                .unwrap()
                .as_image()
                .unwrap()
                .clone()
        };
        // MovieDistortion with zero distortion is the identity.
        let img = gray(3, 1, &[0.2, 0.5, 0.9]);
        let out = run1(
            DagNode {
                id: "md".into(),
                kind: DagNodeKind::MovieDistortion {
                    distortion: 0.0,
                    dispersion: 0.0,
                    fit: false,
                },
            },
            img.clone(),
        );
        assert_eq!(out.data, img.data);

        // PlaneTrackDeform: track quad shifted +1x rectifies the center
        // impulse to the output's left-center pixel.
        let mut impulse = vec![0.0f32; 9];
        impulse[4] = 1.0;
        let out = run1(
            DagNode {
                id: "ptd".into(),
                kind: DagNodeKind::PlaneTrackDeform {
                    track_corners: [[1.0, 0.0], [3.0, 0.0], [3.0, 2.0], [1.0, 2.0]],
                    width: 3,
                    height: 3,
                },
            },
            gray(3, 3, &impulse),
        );
        assert!((out.data[(1 * 3 + 0) * 4] - 1.0).abs() < 1e-5, "plane impulse: {}", out.data[(1 * 3) * 4]);

        // Stabilize2D translation compensates like Translate.
        let out = run1(
            DagNode {
                id: "stab".into(),
                kind: DagNodeKind::Stabilize2D {
                    translation_x: 1.0,
                    translation_y: 0.0,
                    rotation_deg: 0.0,
                    scale: 1.0,
                },
            },
            gray(3, 1, &[1.0, 0.0, 0.0]),
        );
        assert_eq!(out.data[4], 1.0, "stabilized impulse moved right");

        // TrackPosition interpolates between keyframes at ctx frame.
        let dag = CompositorDag {
            nodes: vec![DagNode {
                id: "trk".into(),
                kind: DagNodeKind::TrackPosition {
                    points: vec![[0.0, 0.0, 10.0], [10.0, 100.0, 10.0]],
                },
            }],
            links: vec![],
        };
        let ctx = DagEvalContext {
            frame: 5,
            time_s: 0.0,
            passes: BTreeMap::new(),
            strip: None,
        };
        let all = dag.evaluate_ctx(&ctx, DagEvalBackend::Cpu).unwrap();
        assert_eq!(all.get("trk.position").unwrap(), &DagValue::Vector([50.0, 10.0, 0.0]));
    }

    /// K-CMP7.1 analytic oracles for the 16-mode blend mix.
    #[test]
    fn dag_blendmix_analytic_7() {
        let solid = |px: [f32; 4]| FloatImage {
            width: 1,
            height: 1,
            data: px.to_vec(),
        };
        let run = |mode: BlendMode16, a: [f32; 4], b: [f32; 4]| -> [f32; 4] {
            let mut inputs = BTreeMap::new();
            inputs.insert(AovChannel::Combined, solid(a));
            inputs.insert(AovChannel::Specular, solid(b));
            let dag = CompositorDag {
                nodes: vec![
                    aov_node("base", AovChannel::Combined),
                    aov_node("blend", AovChannel::Specular),
                    DagNode {
                        id: "bm".into(),
                        kind: DagNodeKind::BlendMix {
                            mode,
                            factor: 1.0,
                        },
                    },
                ],
                links: vec![
                    link("base", "image", "bm", "image_a"),
                    link("blend", "image", "bm", "image_b"),
                ],
            };
            let out = dag
                .evaluate_output("bm", "image", &inputs)
                .unwrap()
                .as_image()
                .unwrap()
                .clone();
            [out.data[0], out.data[1], out.data[2], out.data[3]]
        };
        let g = |v: f32| [v, v, v, 1.0];
        assert!((run(BlendMode16::Multiply, g(0.5), g(0.5))[0] - 0.25).abs() < 1e-6);
        assert!((run(BlendMode16::Screen, g(0.5), g(0.5))[0] - 0.75).abs() < 1e-6);
        assert!((run(BlendMode16::Overlay, g(0.25), g(0.75))[0] - 0.375).abs() < 1e-6);
        assert!((run(BlendMode16::HardLight, g(0.25), g(0.75))[0] - 0.8125).abs() < 1e-6);
        assert!((run(BlendMode16::Difference, g(0.75), g(0.25))[0] - 0.5).abs() < 1e-6);
        assert!((run(BlendMode16::ColorDodge, g(0.5), g(0.5))[0] - 1.0).abs() < 1e-6);
        assert!((run(BlendMode16::ColorBurn, g(0.5), g(0.5))[0]).abs() < 1e-6);
        assert!((run(BlendMode16::SoftLight, g(0.5), g(0.5))[0] - 0.5).abs() < 1e-6);
        // Hue mode: gray base keeps saturation 0 -> stays gray.
        let out = run(BlendMode16::Hue, g(0.5), [1.0, 0.0, 0.0, 1.0]);
        assert!((out[0] - 0.5).abs() < 1e-6 && (out[1] - 0.5).abs() < 1e-6, "hue gray: {out:?}");
        // Luminosity mode takes the blend's HSV value (red v=1 -> white).
        let out = run(BlendMode16::Luminosity, g(0.5), [1.0, 0.0, 0.0, 1.0]);
        assert!((out[0] - 1.0).abs() < 1e-6, "luminosity takes blend value: {out:?}");
    }

    /// K-CMP7.2 analytic oracles for scalar Math and VectorMath.
    #[test]
    fn dag_math_vector_analytic_7() {
        let math = |op: MathOp, a: f32, b: f32, c: f32, clamp: bool| -> f32 {
            let dag = CompositorDag {
                nodes: vec![DagNode {
                    id: "m".into(),
                    kind: DagNodeKind::Math {
                        op,
                        value_a: a,
                        value_b: b,
                        value_c: c,
                        clamp,
                    },
                }],
                links: vec![],
            };
            match dag
                .evaluate_ctx(&DagEvalContext::default(), DagEvalBackend::Cpu)
                .unwrap()
                .get("m.value")
                .unwrap()
            {
                DagValue::Float(v) => *v,
                other => panic!("math not float: {other:?}"),
            }
        };
        assert_eq!(math(MathOp::Power, 2.0, 10.0, 0.0, false), 1024.0);
        assert_eq!(math(MathOp::Divide, 1.0, 0.0, 0.0, false), 0.0);
        assert_eq!(math(MathOp::Modulo, -5.0, 3.0, 0.0, false), 1.0);
        assert!((math(MathOp::PingPong, 1.25, 1.0, 0.0, false) - 0.75).abs() < 1e-6);
        assert_eq!(math(MathOp::SmoothMin, 1.0, 0.5, 2.0, false), 1.0);
        assert_eq!(math(MathOp::LessThan, 1.0, 2.0, 0.0, false), 1.0);
        assert!((math(MathOp::Sine, std::f32::consts::FRAC_PI_2, 0.0, 0.0, false) - 1.0).abs() < 1e-6);
        assert_eq!(math(MathOp::Exponent, 2.0, 0.0, 0.0, true), 1.0, "clamp caps at 1");
        assert_eq!(math(MathOp::MultiplyAdd, 2.0, 3.0, 4.0, false), 10.0);
        assert!((math(MathOp::ToDegrees, std::f32::consts::PI, 0.0, 0.0, false) - 180.0).abs() < 1e-4);

        let vmath = |op: VectorMathOp, a: [f32; 3], b: [f32; 3]| -> DagValue {
            let dag = CompositorDag {
                nodes: vec![DagNode {
                    id: "vm".into(),
                    kind: DagNodeKind::VectorMath {
                        op,
                        vector_a: a,
                        vector_b: b,
                        scale: 1.0,
                    },
                }],
                links: vec![],
            };
            let all = dag
                .evaluate_ctx(&DagEvalContext::default(), DagEvalBackend::Cpu)
                .unwrap();
            all.values().next().unwrap().clone()
        };
        assert_eq!(
            vmath(VectorMathOp::CrossProduct, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            DagValue::Vector([0.0, 0.0, 1.0])
        );
        assert_eq!(
            vmath(VectorMathOp::DotProduct, [1.0, 2.0, 3.0], [4.0, 5.0, 6.0]),
            DagValue::Float(32.0)
        );
        assert_eq!(
            vmath(VectorMathOp::Normalize, [3.0, 0.0, 0.0], [0.0; 3]),
            DagValue::Vector([1.0, 0.0, 0.0])
        );
        assert_eq!(
            vmath(VectorMathOp::Project, [2.0, 2.0, 0.0], [1.0, 0.0, 0.0]),
            DagValue::Vector([2.0, 0.0, 0.0])
        );
        assert_eq!(
            vmath(VectorMathOp::Length, [3.0, 4.0, 0.0], [0.0; 3]),
            DagValue::Float(5.0)
        );
    }

    /// K-CMP7.3 analytic oracles for MapRange/Clamp/ColorRamp/FloatCurve.
    #[test]
    fn dag_maprange_clamp_ramp_curve_analytic_7() {
        let run = |node: DagNode| -> DagValue {
            let id = node.id.clone();
            let dag = CompositorDag {
                nodes: vec![node],
                links: vec![],
            };
            dag.evaluate_ctx(&DagEvalContext::default(), DagEvalBackend::Cpu)
                .unwrap()
                .get(&id)
                .cloned()
                .unwrap_or_else(|| {
                    dag.evaluate_ctx(&DagEvalContext::default(), DagEvalBackend::Cpu)
                        .unwrap()
                        .values()
                        .next()
                        .unwrap()
                        .clone()
                })
        };
        let f = |node: DagNode| -> f32 {
            match run(node) {
                DagValue::Float(v) => v,
                other => panic!("expected float, got {other:?}"),
            }
        };
        // MapRange linear 0.5 in [0,1] -> [10,20] = 15.
        assert_eq!(
            f(DagNode {
                id: "mr".into(),
                kind: DagNodeKind::MapRange {
                    value: 0.5,
                    from_min: 0.0,
                    from_max: 1.0,
                    to_min: 10.0,
                    to_max: 20.0,
                    interpolation: MapRangeInterp::Linear,
                    clamp: true,
                    stepped_step: 0.25,
                },
            }),
            15.0
        );
        // Stepped at 0.3 with step 0.25 -> t=0.25 -> 25 in [0,100].
        assert_eq!(
            f(DagNode {
                id: "mr".into(),
                kind: DagNodeKind::MapRange {
                    value: 0.3,
                    from_min: 0.0,
                    from_max: 1.0,
                    to_min: 0.0,
                    to_max: 100.0,
                    interpolation: MapRangeInterp::Stepped,
                    clamp: true,
                    stepped_step: 0.25,
                },
            }),
            25.0
        );
        // Smoothstep midpoint is 0.5 -> 15.
        assert_eq!(
            f(DagNode {
                id: "mr".into(),
                kind: DagNodeKind::MapRange {
                    value: 0.5,
                    from_min: 0.0,
                    from_max: 1.0,
                    to_min: 10.0,
                    to_max: 20.0,
                    interpolation: MapRangeInterp::Smoothstep,
                    clamp: true,
                    stepped_step: 0.25,
                },
            }),
            15.0
        );
        // Clamp MinMax and Range wrap.
        assert_eq!(
            f(DagNode {
                id: "cl".into(),
                kind: DagNodeKind::Clamp {
                    clamp_type: ClampType::MinMax,
                    value: 2.0,
                    min: 0.0,
                    max: 1.0,
                },
            }),
            1.0
        );
        assert!((f(DagNode {
            id: "cl".into(),
            kind: DagNodeKind::Clamp {
                clamp_type: ClampType::Range,
                value: 1.25,
                min: 0.0,
                max: 1.0,
            },
        }) - 0.25)
            .abs()
            < 1e-6);
        // ColorRamp Linear midpoint and Constant hold.
        let ramp = |interp: ColorRampInterp, factor: f32| -> [f32; 4] {
            match run(DagNode {
                id: "cr".into(),
                kind: DagNodeKind::ColorRamp {
                    stops: vec![
                        ColorStop {
                            position: 0.0,
                            color: [1.0, 0.0, 0.0, 1.0],
                        },
                        ColorStop {
                            position: 1.0,
                            color: [0.0, 0.0, 1.0, 1.0],
                        },
                    ],
                    interpolation: interp,
                    factor,
                },
            }) {
                DagValue::Color(c) => c,
                other => panic!("expected color, got {other:?}"),
            }
        };
        assert_eq!(ramp(ColorRampInterp::Linear, 0.5), [0.5, 0.0, 0.5, 1.0]);
        assert_eq!(ramp(ColorRampInterp::Constant, 0.25), [1.0, 0.0, 0.0, 1.0]);
        // FloatCurve two-point midpoint = 5.
        assert!((f(DagNode {
            id: "fc".into(),
            kind: DagNodeKind::FloatCurve {
                points: vec![[0.0, 0.0], [1.0, 10.0]],
                value: 0.5,
            },
        }) - 5.0)
            .abs()
            < 1e-6);
    }

    /// K-CMP7.4 analytic oracles for procedural textures: exact
    /// checker/gradient/wave values, brick center, hash determinism.
    #[test]
    fn dag_procedural_textures_analytic_7() {
        let run = |node: DagNode| -> FloatImage {
            let id = node.id.clone();
            let dag = CompositorDag {
                nodes: vec![node],
                links: vec![],
            };
            dag.evaluate_ctx(&DagEvalContext::default(), DagEvalBackend::Cpu)
                .unwrap()
                .get(&format!("{id}.image"))
                .unwrap()
                .as_image()
                .unwrap()
                .clone()
        };
        // Checker cell 2 on 4x4: parity flips every 2px.
        let out = run(DagNode {
            id: "chk".into(),
            kind: DagNodeKind::CheckerTexture {
                width: 4,
                height: 4,
                color1: [1.0, 0.0, 0.0],
                color2: [0.0, 0.0, 1.0],
                cell_size: 2,
            },
        });
        assert_eq!(&out.data[0..3], &[1.0, 0.0, 0.0], "checker origin color1");
        assert_eq!(&out.data[8..11], &[0.0, 0.0, 1.0], "checker x=2 color2");
        assert_eq!(&out.data[((2 * 4 + 2) * 4)..((2 * 4 + 2) * 4 + 3)], &[1.0, 0.0, 0.0], "checker diag color1");

        // Gradient Linear endpoints exact.
        let out = run(DagNode {
            id: "grd".into(),
            kind: DagNodeKind::GradientTexture {
                gradient_type: GradientType::Linear,
                width: 3,
                height: 1,
            },
        });
        assert_eq!(out.data[0], 0.0);
        assert!((out.data[4] - 0.5).abs() < 1e-6);
        assert!((out.data[8] - 1.0).abs() < 1e-6);

        // Wave Bands sine: phase 0 -> 0.5, quarter period -> 1.0.
        let out = run(DagNode {
            id: "wav".into(),
            kind: DagNodeKind::WaveTexture {
                width: 4,
                height: 1,
                wave_type: WaveType::Bands,
                bands_direction: BandsDirection::X,
                profile: WaveProfile::Sine,
                scale: 1.0,
                distortion: 0.0,
                detail: 2,
                detail_scale: 0.5,
                phase_offset: 0.0,
                seed: 0,
            },
        });
        assert!((out.data[0] - 0.5).abs() < 1e-6, "wave phase0: {}", out.data[0]);
        assert!((out.data[4] - 1.0).abs() < 1e-6, "wave quarter: {}", out.data[4]);

        // Brick: brick center blends color1/color2 50/50 at bias 0;
        // mortar column is the mortar color.
        let out = run(DagNode {
            id: "brk".into(),
            kind: DagNodeKind::BrickTexture {
                width: 16,
                height: 16,
                color1: [0.8, 0.2, 0.1],
                color2: [0.1, 0.2, 0.8],
                mortar_color: [0.5, 0.5, 0.5],
                offset: 0.5,
                offset_frequency: 2,
                squash: 1.0,
                squash_frequency: 2,
                brick_width: 8,
                row_height: 8,
                mortar_size: 1,
                bias: 0.0,
                seed: 0,
            },
        });
        let center = (4 * 16 + 4) * 4;
        assert!((out.data[center] - 0.45).abs() < 1e-6, "brick center blend r: {}", out.data[center]);
        assert_eq!(&out.data[(4 * 16) * 4..(4 * 16) * 4 + 3], &[0.5, 0.5, 0.5], "mortar column");

        // WhiteNoise + Noise determinism and range.
        let wn = |seed: u32| {
            run(DagNode {
                id: "wn".into(),
                kind: DagNodeKind::WhiteNoise {
                    width: 4,
                    height: 4,
                    seed,
                },
            })
        };
        let a = wn(7);
        let b = wn(7);
        assert_eq!(a.data, b.data, "white noise deterministic");
        assert!(a.data.iter().all(|v| (0.0..=1.0).contains(v)));
        let nz = |seed: u32| {
            run(DagNode {
                id: "nz".into(),
                kind: DagNodeKind::NoiseTexture {
                    width: 4,
                    height: 4,
                    scale: 5.0,
                    detail: 2,
                    roughness: 0.5,
                    distortion: 0.0,
                    seed,
                },
            })
        };
        assert_eq!(nz(3).data, nz(3).data, "fbm deterministic");
        assert!(nz(3).data.iter().all(|v| (0.0..=1.0).contains(v)));

        // Range smoke for the remaining generators.
        let vor = run(DagNode {
            id: "vor".into(),
            kind: DagNodeKind::VoronoiTexture {
                width: 8,
                height: 8,
                scale: 5.0,
                feature: VoronoiFeature::F1,
                smoothness: 1.0,
                randomness: 1.0,
                seed: 0,
            },
        });
        assert!(vor.data.iter().all(|v| (0.0..=1.0).contains(v)));
        let gab = run(DagNode {
            id: "gab".into(),
            kind: DagNodeKind::GaborTexture {
                width: 8,
                height: 8,
                scale: 5.0,
                angle_deg: 0.0,
                seed: 0,
            },
        });
        assert!(gab.data.iter().all(|v| (0.0..=1.0).contains(v)));
        let mag = run(DagNode {
            id: "mag".into(),
            kind: DagNodeKind::MagicTexture {
                width: 8,
                height: 8,
                scale: 5.0,
                distortion: 0.0,
                seed: 0,
            },
        });
        assert!(mag.data.iter().all(|v| (0.0..=1.0).contains(v)));
    }

    /// K-CMP8: the Mask node rasterizes its datablock at the context frame.
    #[test]
    fn dag_mask_node_rasterizes_analytic_8() {
        use crate::compositor::mask::{
            MaskBlendMode, MaskDatablock, MaskLayer, MaskPoint, MaskSpline,
        };
        let pt = |x: f32, y: f32| MaskPoint {
            x,
            y,
            handle_left: [x, y],
            handle_right: [x, y],
            feather: 0.0,
        };
        let block = MaskDatablock {
            layers: vec![MaskLayer {
                name: "subject".into(),
                splines: vec![MaskSpline {
                    points: vec![
                        pt(0.25, 0.25),
                        pt(0.75, 0.25),
                        pt(0.75, 0.75),
                        pt(0.25, 0.75),
                    ],
                    cyclic: true,
                    use_fill: true,
                }],
                blend: MaskBlendMode::Replace,
                invert: false,
                alpha: 1.0,
                shape_keys: vec![],
            }],
        };
        let dag = CompositorDag {
            nodes: vec![DagNode {
                id: "mask".into(),
                kind: DagNodeKind::Mask {
                    datablock: block,
                    width: 5,
                    height: 5,
                },
            }],
            links: vec![],
        };
        let out = dag
            .evaluate_ctx(&DagEvalContext::default(), DagEvalBackend::Cpu)
            .unwrap()
            .get("mask.image")
            .unwrap()
            .as_image()
            .unwrap()
            .clone();
        assert_eq!(out.data[(2 * 5 + 2) * 4], 1.0, "mask center filled");
        assert_eq!(out.data[0], 0.0, "mask corner empty");
    }
}
