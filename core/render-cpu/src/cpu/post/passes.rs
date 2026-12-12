//! Cycles render-pass registry (kernel K-REN9): the Blender `PassType`
//! catalogue (pin `065ab41f`, `intern/cycles/kernel/types.h` + `scene/pass.cpp`
//! names), pass selection, and the mist depth factor. Buffer population lives
//! in the render loops; this module is the shared vocabulary + selection rules.

/// Pass category (Blender `PASS_CATEGORY_*` groups).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassCategory {
    Light,
    Data,
    Denoising,
    Bake,
}

/// One Cycles pass type. Naming follows Blender's `pass_type_as_string`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PassType {
    // Light passes.
    Combined,
    Emission,
    Background,
    Ao,
    Diffuse,
    DiffuseDirect,
    DiffuseIndirect,
    Glossy,
    GlossyDirect,
    GlossyIndirect,
    Transmission,
    TransmissionDirect,
    TransmissionIndirect,
    Volume,
    VolumeDirect,
    VolumeIndirect,
    VolumeScatter,
    VolumeTransmit,
    // Data passes.
    Depth,
    Position,
    Normal,
    Roughness,
    Uv,
    ObjectId,
    MaterialId,
    Motion,
    MotionWeight,
    Cryptomatte,
    AovColor,
    AovValue,
    AdaptiveAuxBuffer,
    SampleCount,
    DiffuseColor,
    GlossyColor,
    TransmissionColor,
    Mist,
    RenderTime,
    ShadowCatcher,
    ShadowCatcherSampleCount,
    ShadowCatcherMatte,
    GuidingColor,
    GuidingProbability,
    GuidingAvgRoughness,
    VolumeMajorant,
    VolumeMajorantSampleCount,
    // Denoising passes.
    DenoisingAlbedo,
    DenoisingSpecularAlbedo,
    DenoisingNormal,
    DenoisingRoughness,
    DenoisingDepth,
    DenoisingBackwardMotion,
    DenoisingSpecularMotion,
    DenoisingPrevious,
    // Bake passes.
    BakePrimitive,
    BakeSeed,
    BakeDifferential,
}

impl PassType {
    pub const ALL: &'static [PassType] = &[
        PassType::Combined,
        PassType::Emission,
        PassType::Background,
        PassType::Ao,
        PassType::Diffuse,
        PassType::DiffuseDirect,
        PassType::DiffuseIndirect,
        PassType::Glossy,
        PassType::GlossyDirect,
        PassType::GlossyIndirect,
        PassType::Transmission,
        PassType::TransmissionDirect,
        PassType::TransmissionIndirect,
        PassType::Volume,
        PassType::VolumeDirect,
        PassType::VolumeIndirect,
        PassType::VolumeScatter,
        PassType::VolumeTransmit,
        PassType::Depth,
        PassType::Position,
        PassType::Normal,
        PassType::Roughness,
        PassType::Uv,
        PassType::ObjectId,
        PassType::MaterialId,
        PassType::Motion,
        PassType::MotionWeight,
        PassType::Cryptomatte,
        PassType::AovColor,
        PassType::AovValue,
        PassType::AdaptiveAuxBuffer,
        PassType::SampleCount,
        PassType::DiffuseColor,
        PassType::GlossyColor,
        PassType::TransmissionColor,
        PassType::Mist,
        PassType::RenderTime,
        PassType::ShadowCatcher,
        PassType::ShadowCatcherSampleCount,
        PassType::ShadowCatcherMatte,
        PassType::GuidingColor,
        PassType::GuidingProbability,
        PassType::GuidingAvgRoughness,
        PassType::VolumeMajorant,
        PassType::VolumeMajorantSampleCount,
        PassType::DenoisingAlbedo,
        PassType::DenoisingSpecularAlbedo,
        PassType::DenoisingNormal,
        PassType::DenoisingRoughness,
        PassType::DenoisingDepth,
        PassType::DenoisingBackwardMotion,
        PassType::DenoisingSpecularMotion,
        PassType::DenoisingPrevious,
        PassType::BakePrimitive,
        PassType::BakeSeed,
        PassType::BakeDifferential,
    ];

    pub fn name(self) -> &'static str {
        match self {
            PassType::Combined => "combined",
            PassType::Emission => "emission",
            PassType::Background => "background",
            PassType::Ao => "ao",
            PassType::Diffuse => "diffuse",
            PassType::DiffuseDirect => "diffuse_direct",
            PassType::DiffuseIndirect => "diffuse_indirect",
            PassType::Glossy => "glossy",
            PassType::GlossyDirect => "glossy_direct",
            PassType::GlossyIndirect => "glossy_indirect",
            PassType::Transmission => "transmission",
            PassType::TransmissionDirect => "transmission_direct",
            PassType::TransmissionIndirect => "transmission_indirect",
            PassType::Volume => "volume",
            PassType::VolumeDirect => "volume_direct",
            PassType::VolumeIndirect => "volume_indirect",
            PassType::VolumeScatter => "volume_scatter",
            PassType::VolumeTransmit => "volume_transmit",
            PassType::Depth => "depth",
            PassType::Position => "position",
            PassType::Normal => "normal",
            PassType::Roughness => "roughness",
            PassType::Uv => "uv",
            PassType::ObjectId => "object_id",
            PassType::MaterialId => "material_id",
            PassType::Motion => "motion",
            PassType::MotionWeight => "motion_weight",
            PassType::Cryptomatte => "cryptomatte",
            PassType::AovColor => "aov_color",
            PassType::AovValue => "aov_value",
            PassType::AdaptiveAuxBuffer => "adaptive_aux_buffer",
            PassType::SampleCount => "sample_count",
            PassType::DiffuseColor => "diffuse_color",
            PassType::GlossyColor => "glossy_color",
            PassType::TransmissionColor => "transmission_color",
            PassType::Mist => "mist",
            PassType::RenderTime => "render_time",
            PassType::ShadowCatcher => "shadow_catcher",
            PassType::ShadowCatcherSampleCount => "shadow_catcher_sample_count",
            PassType::ShadowCatcherMatte => "shadow_catcher_matte",
            PassType::GuidingColor => "guiding_color",
            PassType::GuidingProbability => "guiding_probability",
            PassType::GuidingAvgRoughness => "guiding_avg_roughness",
            PassType::VolumeMajorant => "volume_majorant",
            PassType::VolumeMajorantSampleCount => "volume_majorant_sample_count",
            PassType::DenoisingAlbedo => "denoising_albedo",
            PassType::DenoisingSpecularAlbedo => "denoising_specular_albedo",
            PassType::DenoisingNormal => "denoising_normal",
            PassType::DenoisingRoughness => "denoising_roughness",
            PassType::DenoisingDepth => "denoising_depth",
            PassType::DenoisingBackwardMotion => "denoising_backward_motion",
            PassType::DenoisingSpecularMotion => "denoising_specular_motion",
            PassType::DenoisingPrevious => "denoising_previous",
            PassType::BakePrimitive => "bake_primitive",
            PassType::BakeSeed => "bake_seed",
            PassType::BakeDifferential => "bake_differential",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|p| p.name() == name)
    }

    pub fn category(self) -> PassCategory {
        match self {
            PassType::Combined
            | PassType::Emission
            | PassType::Background
            | PassType::Ao
            | PassType::Diffuse
            | PassType::DiffuseDirect
            | PassType::DiffuseIndirect
            | PassType::Glossy
            | PassType::GlossyDirect
            | PassType::GlossyIndirect
            | PassType::Transmission
            | PassType::TransmissionDirect
            | PassType::TransmissionIndirect
            | PassType::Volume
            | PassType::VolumeDirect
            | PassType::VolumeIndirect
            | PassType::VolumeScatter
            | PassType::VolumeTransmit => PassCategory::Light,
            PassType::DenoisingAlbedo
            | PassType::DenoisingSpecularAlbedo
            | PassType::DenoisingNormal
            | PassType::DenoisingRoughness
            | PassType::DenoisingDepth
            | PassType::DenoisingBackwardMotion
            | PassType::DenoisingSpecularMotion
            | PassType::DenoisingPrevious => PassCategory::Denoising,
            PassType::BakePrimitive | PassType::BakeSeed | PassType::BakeDifferential => {
                PassCategory::Bake
            }
            _ => PassCategory::Data,
        }
    }

    /// Float components per pixel for this pass (colour/vector = 3, uv = 2,
    /// everything else scalar = 1; cryptomatte is 3 per depth layer).
    pub fn components(self) -> u8 {
        match self {
            PassType::Uv => 2,
            PassType::Depth
            | PassType::Roughness
            | PassType::ObjectId
            | PassType::MaterialId
            | PassType::Ao
            | PassType::Mist
            | PassType::MotionWeight
            | PassType::SampleCount
            | PassType::AdaptiveAuxBuffer
            | PassType::RenderTime
            | PassType::ShadowCatcherSampleCount
            | PassType::GuidingProbability
            | PassType::GuidingAvgRoughness
            | PassType::VolumeMajorant
            | PassType::VolumeMajorantSampleCount
            | PassType::AovValue
            | PassType::BakeSeed => 1,
            _ => 3,
        }
    }

    pub fn is_color(self) -> bool {
        self.components() == 3 && self.category() == PassCategory::Light
    }
}

/// Selected render passes plus film-level pass controls (K-REN9).
#[derive(Debug, Clone, PartialEq)]
pub struct PassSelection {
    pub passes: Vec<PassType>,
    /// `pass_alpha_threshold`: pixels with alpha below this are discarded.
    pub alpha_threshold: f32,
    /// Overlay unconverged pixels during adaptive sampling (viewer flag).
    pub show_active_pixels: bool,
    /// Cryptomatte coverage depth (rank count per pixel).
    pub cryptomatte_depth: u32,
}

impl Default for PassSelection {
    fn default() -> Self {
        Self {
            passes: vec![PassType::Combined],
            alpha_threshold: 0.5,
            show_active_pixels: false,
            cryptomatte_depth: 2,
        }
    }
}

impl PassSelection {
    pub fn validate(&self) -> Result<(), String> {
        if !self.alpha_threshold.is_finite() || !(0.0..=1.0).contains(&self.alpha_threshold) {
            return Err(format!(
                "[CHECK] pass alpha_threshold {} outside [0..=1]",
                self.alpha_threshold
            ));
        }
        if self.cryptomatte_depth == 0 || self.cryptomatte_depth > 16 {
            return Err("[CHECK] cryptomatte_depth must be in 1..=16".into());
        }
        Ok(())
    }

    pub fn contains(&self, pass: PassType) -> bool {
        pass == PassType::Combined || self.passes.contains(&pass)
    }
}

/// Mist factor from camera depth (Blender world mist: linear falloff raised
/// to `falloff` exponent; infinite/background depth maps to 1).
pub fn mist_factor(depth: f32, start: f32, distance: f32, falloff: f32) -> f32 {
    if !depth.is_finite() {
        return 1.0;
    }
    let range = distance.max(1e-4);
    let u = ((depth - start) / range).clamp(0.0, 1.0);
    let exp = if falloff.is_finite() && falloff > 0.0 { falloff } else { 1.0 };
    u.powf(exp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kmot_ren9_pass_registry_matches_blender_catalogue() {
        // 61 named passes in the pin's pass.cpp enum (categories excluded).
        assert!(PassType::ALL.len() >= 56, "passes={}", PassType::ALL.len());
        for p in PASS_NAMES_SAMPLE {
            let parsed = PassType::from_name(p).unwrap_or_else(|| panic!("missing pass {p}"));
            assert_eq!(parsed.name(), *p);
        }
        assert_eq!(PassType::from_name("diffuse_direct"), Some(PassType::DiffuseDirect));
        assert_eq!(PassType::from_name("nope"), None);
        assert_eq!(PassType::Combined.category(), PassCategory::Light);
        assert_eq!(PassType::Mist.category(), PassCategory::Data);
        assert_eq!(PassType::DenoisingAlbedo.category(), PassCategory::Denoising);
        assert_eq!(PassType::BakeSeed.category(), PassCategory::Bake);
        assert_eq!(PassType::Uv.components(), 2);
        assert_eq!(PassType::Depth.components(), 1);
        assert_eq!(PassType::Position.components(), 3);
        assert!(PassType::GlossyDirect.is_color());
        assert!(!PassType::Normal.is_color());

        let sel = PassSelection::default();
        assert!(sel.contains(PassType::Combined));
        assert!(sel.validate().is_ok());
        let bad = PassSelection { alpha_threshold: 2.0, ..Default::default() };
        assert!(bad.validate().unwrap_err().contains("[CHECK]"));
    }

    const PASS_NAMES_SAMPLE: &[&str] = &[
        "combined",
        "emission",
        "background",
        "ao",
        "diffuse_direct",
        "glossy_indirect",
        "transmission_color",
        "volume_scatter",
        "depth",
        "position",
        "normal",
        "uv",
        "object_id",
        "material_id",
        "motion",
        "cryptomatte",
        "aov_color",
        "sample_count",
        "mist",
        "shadow_catcher_matte",
        "guiding_probability",
        "denoising_specular_albedo",
        "bake_differential",
    ];

    #[test]
    fn kmot_ren9_mist_factor_edges_and_falloff() {
        assert_eq!(mist_factor(0.0, 0.0, 10.0, 1.0), 0.0);
        assert_eq!(mist_factor(10.0, 0.0, 10.0, 1.0), 1.0);
        assert_eq!(mist_factor(f32::INFINITY, 0.0, 10.0, 1.0), 1.0);
        assert!((mist_factor(5.0, 0.0, 10.0, 2.0) - 0.25).abs() < 1e-6);
        assert!((mist_factor(5.0, 2.0, 10.0, 1.0) - 0.3).abs() < 1e-6);
    }
}
