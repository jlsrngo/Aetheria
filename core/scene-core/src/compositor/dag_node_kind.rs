use super::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DagNodeKind {
    AovImageInput { channel: AovChannel },
    ValueInput { value: f32 },
    ColorInput { color: [f32; 4] },
    VectorInput { vector: [f32; 3] },
    Blur {
        radius: usize,
        #[serde(default)]
        blur_type: BlurType,
        #[serde(default = "default_blur_sigma")]
        sigma: f32,
    },
    DilateErode {
        iterations: usize,
        erode: bool,
        #[serde(default)]
        mode: DilateErodeMode,
        #[serde(default)]
        distance: f32,
    },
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
    BrightContrast { brightness: f32, contrast: f32 },
    Mix {
        #[serde(default = "default_mix_factor")]
        factor: f32,
    },
    MaskMultiply,
    Viewer,
    GroupInput {
        name: String,
        #[serde(default)]
        socket_type: SocketType,
    },
    GroupOutput {
        name: String,
        #[serde(default)]
        socket_type: SocketType,
    },
    GroupInstance { template: Box<DagTemplate> },
    RepeatZone {
        iterations: usize,
        #[serde(default)]
        carried: Vec<String>,
        body: Box<DagTemplate>,
    },
    BundleCreate { fields: Vec<DagSocketDecl> },
    Unbundle { fields: Vec<DagSocketDecl> },
    Split {
        #[serde(default)]
        axis: SplitAxis,
        #[serde(default = "default_mix_factor")]
        factor: f32,
    },
    FileOutput {
        slots: Vec<FileSlot>,
        #[serde(default)]
        exr_path: Option<String>,
    },
    RenderLayers { passes: Vec<String> },
    BlankImage {
        width: u32,
        height: u32,
        color: [f32; 4],
    },
    SceneTime,
    Switch {
        #[serde(default)]
        switch_default: bool,
    },
    SwitchView,
    DepthCombine {
        #[serde(default)]
        blur_radius: u32,
    },
    RelativeToPixel { width: u32, height: u32 },
    Image { path: String },
    ImageInfo,
    ImageCoordinates { width: u32, height: u32 },
    BokehImage {
        size: u32,
        blades: u32,
        rotation_deg: f32,
        ratio: f32,
    },
    TimeCurve { points: Vec<[f32; 2]> },
    StripInfo,
    BilateralBlur {
        sigma_color: f32,
        sigma_space: f32,
    },
    DirectionalBlur {
        iterations: u32,
        angle_deg: f32,
        distance: f32,
        #[serde(default)]
        mode: DirectionalMode,
    },
    Filter {
        #[serde(default)]
        kind: FilterKind,
        #[serde(default = "default_filter_factor")]
        factor: f32,
    },
    Convolve {
        kernel: Vec<f32>,
        kernel_width: u32,
        kernel_height: u32,
    },
    Pixelate { pixel_size: u32 },
    Posterize { steps: u32 },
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
    BokehBlur,
    Defocus {
        focus_z: f32,
        max_blur: f32,
        #[serde(default = "default_one_f32")]
        scale: f32,
    },
    VectorBlur {
        #[serde(default = "default_vector_samples")]
        samples: u32,
        #[serde(default = "default_one_f32")]
        scale: f32,
    },
    AntiAliasing {
        #[serde(default = "default_smaa_threshold")]
        threshold: f32,
    },
    Denoise {
        #[serde(default = "default_mix_factor")]
        sigma_color: f32,
        #[serde(default = "default_one_f32")]
        sigma_space: f32,
    },
    Despeckle,
    Inpaint,
    Kuwahara {
        #[serde(default)]
        mode: KuwaharaMode,
        #[serde(default = "default_kuwahara_radius")]
        radius: u32,
    },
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
    Exposure { exposure: f32 },
    Levels {
        #[serde(default)]
        channel: LevelsChannel,
    },
    Normalize,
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
    AlphaConvert {
        #[serde(default)]
        premultiply: bool,
    },
    AlphaOver {
        #[serde(default)]
        mode: AlphaOverMode,
        #[serde(default = "default_one_f32")]
        factor: f32,
    },
    SetAlpha,
    Invert,
    RgbToBw,
    CombineColor {
        #[serde(default)]
        mode: CombineMode,
        #[serde(default = "default_combine_values")]
        values: [f32; 4],
    },
    SeparateColor {
        #[serde(default)]
        mode: CombineMode,
    },
    ConvertColorSpace {
        #[serde(default = "default_colorspace_linear")]
        from: String,
        #[serde(default = "default_colorspace_srgb")]
        to: String,
        #[serde(default)]
        config_yaml: String,
    },
    ConvertToDisplay {
        #[serde(default = "default_view_standard")]
        view: String,
        #[serde(default = "default_display_srgb")]
        display: String,
    },
    Normal,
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
    DoubleEdgeMask,
    MaskToSdf,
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
    KeyingScreen {
        #[serde(default = "default_key_color")]
        key_color: [f32; 3],
    },
    ChromaKey {
        #[serde(default = "default_key_color")]
        key_color: [f32; 3],
        #[serde(default = "default_chroma_threshold")]
        threshold: f32,
        #[serde(default = "default_key_low")]
        smoothness: f32,
    },
    ColorKey {
        #[serde(default = "default_key_color")]
        key_color: [f32; 3],
        #[serde(default = "default_key_low")]
        threshold: f32,
    },
    ChannelKey {
        #[serde(default)]
        channel: KeyChannel,
        #[serde(default = "default_key_low")]
        low: f32,
        #[serde(default = "default_key_high")]
        high: f32,
    },
    DifferenceKey {
        #[serde(default = "default_key_low")]
        low: f32,
        #[serde(default = "default_clip_white")]
        high: f32,
    },
    DistanceKey {
        #[serde(default = "default_key_color")]
        key_color: [f32; 3],
        #[serde(default)]
        low: f32,
        #[serde(default = "default_one_f32")]
        high: f32,
    },
    LuminanceKey {
        #[serde(default = "default_key_low")]
        low: f32,
        #[serde(default = "default_key_high")]
        high: f32,
    },
    ColorSpill {
        #[serde(default = "default_key_color")]
        key_color: [f32; 3],
        #[serde(default)]
        balance: f32,
        #[serde(default = "default_one_f32")]
        strength: f32,
    },
    Cryptomatte {
        #[serde(default)]
        names: Vec<String>,
        #[serde(default)]
        ids: Vec<f32>,
        #[serde(default)]
        tolerance: f32,
    },
    IdMask {
        #[serde(default)]
        index: u32,
    },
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
    Translate {
        #[serde(default)]
        x: f32,
        #[serde(default)]
        y: f32,
    },
    Rotate {
        #[serde(default)]
        angle_deg: f32,
    },
    Scale {
        #[serde(default = "default_one_f32")]
        scale_x: f32,
        #[serde(default = "default_one_f32")]
        scale_y: f32,
    },
    Flip {
        #[serde(default)]
        axis: FlipAxis,
    },
    Crop {
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    },
    CornerPin {
        top_left: [f32; 2],
        top_right: [f32; 2],
        bottom_right: [f32; 2],
        bottom_left: [f32; 2],
    },
    Displace {
        #[serde(default = "default_one_f32")]
        scale_x: f32,
        #[serde(default = "default_one_f32")]
        scale_y: f32,
    },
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
    MapUv,
    BlendMix {
        #[serde(default)]
        mode: BlendMode16,
        #[serde(default = "default_one_f32")]
        factor: f32,
    },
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
    ColorRamp {
        #[serde(default)]
        stops: Vec<ColorStop>,
        #[serde(default)]
        interpolation: ColorRampInterp,
        #[serde(default)]
        factor: f32,
    },
    FloatCurve {
        #[serde(default)]
        points: Vec<[f32; 2]>,
        #[serde(default)]
        value: f32,
    },
    MovieDistortion {
        #[serde(default)]
        distortion: f32,
        #[serde(default)]
        dispersion: f32,
        #[serde(default)]
        fit: bool,
    },
    PlaneTrackDeform {
        track_corners: [[f32; 2]; 4],
        width: u32,
        height: u32,
    },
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
    TrackPosition {
        points: Vec<[f32; 3]>,
    },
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
    GradientTexture {
        #[serde(default)]
        gradient_type: GradientType,
        width: u32,
        height: u32,
    },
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
    WhiteNoise {
        width: u32,
        height: u32,
        #[serde(default)]
        seed: u32,
    },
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
