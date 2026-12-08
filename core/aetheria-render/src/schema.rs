//! Declarative JSON contract (`rig-film.json`) for Aetheria Rig 3D & 2.5D films.

use serde::{Deserialize, Serialize};

fn default_version() -> u32 {
    1
}
fn default_mode() -> String {
    "3d-stickman".to_string()
}
fn default_width() -> u32 {
    1280
}
fn default_height() -> u32 {
    720
}
fn default_fps() -> u32 {
    24
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NprV3Settings {
    #[serde(alias = "outlineWidthPx")]
    pub outline_width_px: f32,
    #[serde(alias = "outlineWidthScale", skip_serializing_if = "Option::is_none")]
    pub outline_width_scale: Option<f32>,
    #[serde(alias = "outlineInkHex", skip_serializing_if = "Option::is_none")]
    pub outline_ink_hex: Option<String>,
    #[serde(alias = "rimStrength", skip_serializing_if = "Option::is_none")]
    pub rim_strength: Option<f32>,
    #[serde(alias = "creaseDeg")]
    pub crease_deg: f32,
    #[serde(alias = "albedoEdgeThresh")]
    pub albedo_edge_thresh: f32,
    #[serde(alias = "outlineDarken")]
    pub outline_darken: f32,
    #[serde(alias = "shadeSteps")]
    pub shade_steps: u32,
}

impl Default for NprV3Settings {
    fn default() -> Self {
        Self {
            outline_width_px: 1.0,
            outline_width_scale: None,
            outline_ink_hex: None,
            rim_strength: None,
            crease_deg: 50.0,
            albedo_edge_thresh: 0.14,
            outline_darken: 0.50,
            shade_steps: 2,
        }
    }
}

pub fn parse_strict_hex_rgb(hex: &str) -> Result<[f32; 3], String> {
    let s = hex.trim();
    let body = s
        .strip_prefix('#')
        .ok_or_else(|| format!("[CHECK] invalid hex color '{hex}' (expected #RRGGBB or #RRGGBBAA)"))?;
    if body.len() != 6 && body.len() != 8 {
        return Err(format!(
            "[CHECK] invalid hex color '{hex}' (expected #RRGGBB or #RRGGBBAA)"
        ));
    }
    let parse_byte = |range: std::ops::Range<usize>| -> Result<f32, String> {
        u8::from_str_radix(&body[range], 16)
            .map(|v| v as f32 / 255.0)
            .map_err(|_| format!("[CHECK] invalid hex color '{hex}'"))
    };
    let r = parse_byte(0..2)?;
    let g = parse_byte(2..4)?;
    let b = parse_byte(4..6)?;
    if body.len() == 8 {
        let _ = parse_byte(6..8)?;
    }
    Ok([r, g, b])
}

impl NprV3Settings {
    pub fn effective_outline_width_px(&self) -> f32 {
        (self.outline_width_px * self.outline_width_scale.unwrap_or(1.0)).clamp(0.0, 3.0)
    }

    pub fn parsed_outline_ink_rgb(&self) -> Option<[f32; 3]> {
        self.outline_ink_hex
            .as_deref()
            .and_then(|h| parse_strict_hex_rgb(h).ok())
    }

    pub fn validate(&self) -> Result<(), String> {
        if !self.outline_width_px.is_finite()
            || !(0.0..=3.0).contains(&self.outline_width_px)
            || !self.crease_deg.is_finite()
            || !(0.0..=180.0).contains(&self.crease_deg)
            || !self.albedo_edge_thresh.is_finite()
            || self.albedo_edge_thresh < 0.0
            || !self.outline_darken.is_finite()
            || !(0.0..=1.0).contains(&self.outline_darken)
            || !(1..=8).contains(&self.shade_steps)
        {
            return Err("[CHECK] npr_v3_settings values out of range".to_string());
        }
        if let Some(scale) = self.outline_width_scale {
            if !scale.is_finite() || !(0.0..=3.0).contains(&scale) {
                return Err(format!(
                    "[CHECK] npr_v3_settings.outline_width_scale={scale} must be in 0.0..=3.0"
                ));
            }
        }
        if let Some(rim) = self.rim_strength {
            if !rim.is_finite() || !(0.0..=2.0).contains(&rim) {
                return Err(format!(
                    "[CHECK] npr_v3_settings.rim_strength={rim} must be in 0.0..=2.0"
                ));
            }
        }
        if let Some(ref ink) = self.outline_ink_hex {
            parse_strict_hex_rgb(ink)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RigFilmSpec {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default = "default_mode")]
    pub mode: String,
    #[serde(default = "default_width")]
    pub width: u32,
    #[serde(default = "default_height")]
    pub height: u32,
    #[serde(default = "default_fps")]
    pub fps: u32,
    /// Optional Japanese anime "on-2s" stepped actor pose quantization (e.g. `12` fps while camera remains smooth at 24/30fps).
    #[serde(default, alias = "animeSteppedFps")]
    pub anime_stepped_fps: Option<u32>,
    /// Optional render pipeline profile (`"npr_v2"` vs `"legacy"`). Production callers default to `"npr_v2"`.
    #[serde(default, alias = "renderProfile")]
    pub render_profile: Option<String>,
    /// Optional painterly shader & sketchy ink strength in `0.0..=1.0` (defaults to `0.22` in `npr_v2`).
    #[serde(default, alias = "painterlyStrength")]
    pub painterly_strength: Option<f32>,
    /// Optional NprV3 outline and shading controls; ignored by Legacy and NprV2.
    #[serde(default, alias = "nprV3Settings")]
    pub npr_v3_settings: Option<NprV3Settings>,
    #[serde(default)]
    pub audio: Option<AudioSpec>,
    #[serde(default)]
    pub stage: StageSpec,
    #[serde(default)]
    pub actors: Vec<ActorSpec>,
    #[serde(default)]
    pub timeline: Vec<TimelineBeat>,
    #[serde(default)]
    pub camera: Vec<CameraBeat>,
    /// Optional physics payload (simulated externally in `motion-core`, not inside the renderer).
    #[serde(default)]
    pub physics: Option<serde_json::Value>,
    /// Optional pre-baked physics timeline payload.
    #[serde(default, alias = "physicsBake")]
    pub physics_bake: Option<serde_json::Value>,
    /// Optional style pack ID or workspace `*.style.json` path (`aetheria.style/v1`).
    #[serde(default)]
    pub style: Option<String>,
    /// Optional 3D stylized particle emitters (`aetheria.emitter/v1`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub emitters: Vec<ParticleEmitterInstanceSpec>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ParticleEmitterAtSpec {
    World {
        pos: [f32; 3],
    },
    ActorBone {
        actor: String,
        bone: String,
        #[serde(default)]
        offset: [f32; 3],
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParticleEmitterInstanceSpec {
    pub emitter: String,
    pub at: ParticleEmitterAtSpec,
    pub t: [f32; 2],
    #[serde(default = "default_one")]
    pub intensity: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
}

impl RigFilmSpec {
    /// Computes total film duration from timeline and camera beats (minimum 0.5s).
    pub fn duration_sec(&self) -> f32 {
        let mut max_t = 0.0f32;
        for b in &self.timeline {
            if b.t[1] > max_t {
                max_t = b.t[1];
            }
        }
        for c in &self.camera {
            if c.t[1] > max_t {
                max_t = c.t[1];
            }
        }
        max_t.max(0.5)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.width < 64 || self.width > 3840 || self.height < 64 || self.height > 3840 {
            return Err(format!(
                "Invalid rig film dimensions {}x{} (must be 64..=3840)",
                self.width, self.height
            ));
        }
        if self.fps == 0 || self.fps > 120 {
            return Err(format!("Invalid fps {} (must be 1..=120)", self.fps));
        }
        if let Some(ref prof) = self.render_profile {
            let low = prof.trim().to_ascii_lowercase();
            if !low.is_empty()
                && !matches!(
                    low.as_str(),
                    "legacy" | "npr_v2" | "nprv2" | "v2" | "npr_v3" | "nprv3" | "v3"
                )
            {
                return Err(format!(
                    "[CHECK] unknown render_profile '{}' (use 'npr_v3', 'npr_v2', or 'legacy')",
                    prof
                ));
            }
        }
        if let Some(ref settings) = self.npr_v3_settings {
            settings.validate()?;
        }
        if let Some(ps) = self.painterly_strength {
            if !ps.is_finite() || !(0.0..=1.0).contains(&ps) {
                return Err(format!(
                    "[CHECK] painterly_strength {} must be in 0.0..=1.0",
                    ps
                ));
            }
        }
        if self.actors.is_empty() && self.stage.props.is_empty() {
            return Err("rig-film.json must define at least one actor or stage prop".to_string());
        }
        crate::stage::validate_stage_preset(&self.stage)?;
        for a in &self.actors {
            for (field, path_opt) in [
                ("model_path", a.model_path.as_deref()),
                ("model_profile", a.model_profile.as_deref()),
                ("channel_motion_path", a.channel_motion_path.as_deref()),
                ("part_set", a.part_set.as_deref()),
                ("character_def", a.character_def.as_deref()),
                ("retarget_clip_path", a.retarget_clip_path.as_deref()),
            ] {
                if let Some(mp) = path_opt {
                    let trimmed = mp.trim();
                    if trimmed.contains("..") || std::path::Path::new(trimmed).is_absolute() {
                        return Err(format!(
                            "Actor '{}' {} '{}' escapes isolated workspace",
                            a.id, field, trimmed
                        ));
                    }
                }
            }
            if let Some(ref ps) = a.inline_part_set {
                crate::part_spec::validate_part_set(ps)?;
            }
            if let Some(ref cdef) = a.inline_character_def {
                cdef.validate_against(crate::character_def::CharacterCatalog::load_embedded())?;
            }
            if let Some(ref cm) = a.inline_channel_motion {
                cm.compile(crate::control_channels::ControlChannels::load_embedded())?;
            }
            if let Some(ref sm) = a.skin_mode {
                let s = sm.trim().to_ascii_lowercase();
                if !matches!(
                    s.as_str(),
                    "" | "mannequin" | "capsule" | "unified" | "unified_anime"
                ) {
                    return Err(format!(
                        "[CHECK] Actor '{}' unknown skinMode='{}' (valid values: [mannequin, unified])",
                        a.id, sm
                    ));
                }
            }
            if let Some(ref morphs) = a.morphs {
                morphs.validate(&format!("Actor '{}'.morphs", a.id))?;
            }
            if let Some(ref ps) = a.palette_swap {
                crate::part_tree::validate_palette_swap(
                    ps,
                    &format!("Actor '{}'.palette_swap", a.id),
                )?;
            }
        }
        for (bi, b) in self.timeline.iter().enumerate() {
            if !b.t[0].is_finite() || !b.t[1].is_finite() || b.t[1] < b.t[0] {
                return Err(format!(
                    "Invalid timeline beat range [{}, {}]",
                    b.t[0], b.t[1]
                ));
            }
            if b.intent.len() > crate::recipe::MAX_INTENTS_PER_BEAT {
                return Err(format!(
                    "[CHECK] timeline[{bi}].intent has {} entries (limit {})",
                    b.intent.len(),
                    crate::recipe::MAX_INTENTS_PER_BEAT
                ));
            }
            if !b.intent.is_empty() {
                if let Some(actor) = self.actors.iter().find(|a| a.id == b.actor) {
                    if let Some(ref icm) = actor.inline_channel_motion {
                        let is_ov = icm
                            .layer_mode
                            .as_deref()
                            .is_some_and(|s| s.trim().eq_ignore_ascii_case("overlay"));
                        if !is_ov {
                            return Err(format!(
                                "[CHECK] timeline[{bi}].intent is incompatible with inlineChannelMotion replace mode on actor '{}' (change layerMode to 'overlay')",
                                actor.id
                            ));
                        }
                    }
                    if !actor.control_rig_keys.is_empty()
                        && !actor
                            .control_rig_layer_mode
                            .as_deref()
                            .is_some_and(|s| s.trim().eq_ignore_ascii_case("overlay"))
                    {
                        return Err(format!(
                            "[CHECK] timeline[{bi}].intent is incompatible with controlRigKeys replace mode on actor '{}' (set controlRigLayerMode: 'overlay')",
                            actor.id
                        ));
                    }
                }
                let cat = crate::recipe::RecipeCatalog::load_embedded();
                let reg = crate::control_channels::ControlChannels::load_embedded();
                let beat_dur = (b.t[1] - b.t[0]).max(0.0);
                let mut used_groups: std::collections::HashMap<String, String> =
                    std::collections::HashMap::new();
                for (ii, item) in b.intent.iter().enumerate() {
                    let s_sec = item.start_sec.unwrap_or(0.0);
                    if !s_sec.is_finite() || s_sec < 0.0 {
                        return Err(format!(
                            "[CHECK] timeline[{bi}].intent[{ii}].startSec={s_sec} must be >= 0"
                        ));
                    }
                    let recipe_def = cat.require(item.recipe.trim())?;
                    let outcome = recipe_def.compile(item.params.as_ref(), beat_dur, s_sec, reg)?;
                    for grp in crate::recipe::touched_channel_groups(&outcome.compiled, reg) {
                        if let Some(prev_recipe) =
                            used_groups.insert(grp.clone(), recipe_def.id.clone())
                        {
                            return Err(format!(
                                "[CHECK] timeline[{bi}].intent: recipes '{prev_recipe}' and '{}' both touch group '{grp}' in the same beat",
                                recipe_def.id
                            ));
                        }
                    }
                }
            }
            if let Some(ref mc) = b.motion_clip {
                let trimmed = mc.trim();
                if trimmed.contains("..") || std::path::Path::new(trimmed).is_absolute() {
                    return Err(format!(
                        "[CHECK] timeline beat motion_clip '{}' escapes isolated workspace",
                        trimmed
                    ));
                }
            }
            if let Some(ref rc) = b.retarget_clip_path {
                let trimmed = rc.trim();
                if trimmed.contains("..") || std::path::Path::new(trimmed).is_absolute() {
                    return Err(format!(
                        "[CHECK] timeline beat retarget_clip_path '{}' escapes isolated workspace",
                        trimmed
                    ));
                }
            }
            if let Some(ref ps) = b.palette_swap {
                crate::part_tree::validate_palette_swap(ps, "TimelineBeat.palette_swap")?;
            }
            for (part, pivot) in &b.part_pivots {
                if part.trim().is_empty()
                    || pivot
                        .iter()
                        .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
                {
                    return Err(format!(
                        "Invalid TimelineBeat.part_pivots entry '{}' (pivot components must be finite and in 0.0..=1.0)",
                        part
                    ));
                }
            }
        }
        for cb in &self.camera {
            if let Some(m) = cb.margin {
                if !m.is_finite() || !(0.0..=0.4).contains(&m) {
                    return Err(format!(
                        "[CHECK] CameraBeat margin {} must be in 0.0..=0.4",
                        m
                    ));
                }
            }
            if let Some(fs) = cb.fit_samples {
                if fs == 0 || fs > 256 {
                    return Err(format!(
                        "[CHECK] CameraBeat fit_samples {} must be in 1..=256",
                        fs
                    ));
                }
            }
        }
        for cm in &self.stage.cloth_meshes {
            if cm.id.trim().is_empty() {
                return Err("[CHECK] stage.clothMeshes entry id cannot be empty".to_string());
            }
        }
        for actor in &self.actors {
            if !actor.constraints.is_empty() {
                crate::constraints::validate_rig_constraint_stack(&actor.constraints)?;
            }
            for cm in &actor.cloth_meshes {
                if cm.id.trim().is_empty() {
                    return Err(format!(
                        "[CHECK] actor '{}' clothMeshes entry id cannot be empty",
                        actor.id
                    ));
                }
            }
        }
        crate::universal_motion::validate_universal_spec(self)?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClothPinBinding {
    pub index: usize,
    pub bone: String,
    #[serde(default)]
    pub offset_local: [f32; 3],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClothMeshSceneSpec {
    pub id: String,
    #[serde(default)]
    pub spec: serde_json::Value,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub floor_y: Option<f32>,
    #[serde(default)]
    pub capsules: Vec<serde_json::Value>,
    #[serde(default)]
    pub sample_fps: Option<f32>,
    /// Optional per-vertex bone pin bindings (`[{index, bone, offsetLocal}]`) evaluated per frame.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pinned_bindings: Vec<ClothPinBinding>,
    /// Optional collider profile name (e.g. `"anime_humanoid"`) loaded from `assets/physics/collider_profiles/`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colliders_from: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AudioSpec {
    #[serde(default)]
    pub vo: Option<String>,
    #[serde(default)]
    pub bgm: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StageSpec {
    #[serde(default)]
    pub preset: Option<String>,
    #[serde(default, alias = "backdrop25d")]
    pub backdrop_25d: Option<String>,
    #[serde(default, alias = "backdropLayers")]
    pub backdrop_layers: Vec<BackdropLayerSpec>,
    #[serde(default, alias = "skyTop")]
    pub sky_top: Option<String>,
    #[serde(default, alias = "skyBottom")]
    pub sky_bottom: Option<String>,
    #[serde(default, alias = "groundColor")]
    pub ground_color: Option<String>,
    #[serde(default)]
    pub props: Vec<PropSpec>,
    #[serde(default, alias = "clothMeshes")]
    pub cloth_meshes: Vec<ClothMeshSceneSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackdropLayerSpec {
    pub image: String,
    #[serde(default = "default_backdrop_z", alias = "depthZ")]
    pub depth_z: f32,
    #[serde(default = "default_backdrop_width")]
    pub width: f32,
    #[serde(default = "default_backdrop_height")]
    pub height: f32,
    #[serde(default)]
    pub offset: [f32; 2],
    #[serde(default = "default_one")]
    pub parallax: f32,
}

fn default_backdrop_z() -> f32 {
    -5.0
}
fn default_backdrop_width() -> f32 {
    12.0
}
fn default_backdrop_height() -> f32 {
    6.75
}
fn default_one() -> f32 {
    1.0
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PropSpec {
    pub id: String,
    pub kind: String,
    #[serde(default)]
    pub pos: [f32; 3],
    #[serde(default)]
    pub yaw: f32,
    #[serde(default = "default_one")]
    pub scale: f32,
    #[serde(default, alias = "seatHeight")]
    pub seat_height: Option<f32>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub keys: Vec<crate::universal_motion::PropTransformKey>,
    #[serde(default, alias = "attachTo")]
    pub attach_to: Option<crate::universal_motion::PropAttachmentSpec>,
    /// Optional universal parametric generator (`Part 10/19`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generator: Option<crate::parametric::generator::ParametricGeneratorSpec>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ActorSpec {
    pub id: String,
    #[serde(default = "default_preset")]
    pub preset: String,
    #[serde(default, alias = "startPos")]
    pub start_pos: [f32; 3],
    #[serde(default, alias = "startYaw")]
    pub start_yaw: f32,
    #[serde(default = "default_one")]
    pub scale: f32,
    #[serde(default, alias = "styleOverride")]
    pub style_override: Option<StyleOverride>,
    /// When true, hides the default mannequin 3D body limbs so only LLM-attached 2.5D character artwork renders
    /// while remaining 100% driven by the mannequin's 22-bone IK motion.
    #[serde(default, alias = "hideMannequinBody")]
    pub hide_mannequin_body: bool,
    /// User- or LLM-created custom anchor pointers attached to any bone (`Head`, `HandR`, `SpineUpper`, etc.).
    #[serde(default)]
    pub pointers: Vec<RigPointerSpec>,
    /// 2.5D PNG character parts / sprites / props attached to any bone or custom pointer id.
    #[serde(default)]
    pub attachments: Vec<RigAttachmentSpec>,
    /// Manual pose keyframes (e.g. created by dragging joint dots in the Mannequin UI popup or authored by the LLM).
    #[serde(default, alias = "manualPoses")]
    pub manual_poses: Vec<ManualPoseKeyframe>,
    /// Optional per-bone angular pendulum spring overrides (defaults to natural Head + ForeArm follow-through).
    #[serde(default, alias = "springBones")]
    pub spring_bones: Vec<BoneSpringSpec>,
    /// Optional body proportion preset override (`"chibi"` or `"anime"` / `"hero"`).
    #[serde(default)]
    pub proportions: Option<String>,
    /// Optional continuous data-driven proportion overrides (height, headToBody, per-bone lengths).
    #[serde(default, alias = "proportionsOverride")]
    pub proportions_override: Option<crate::skeleton::RigProportionsOverride>,
    /// Optional 2.5D animated sprite clip directory map (e.g. `{ "walk": "sprites/aria-walk", "run": "sprites/aria-run" }`)
    /// produced by `POST /api/studio/rig/sprite-ingest` (video2dsprite pipeline).
    /// Optional workspace-relative path to a real 3D anime `.glb` / `.gltf` / `.vrm` character model
    /// rendered with MToon cel-shading, 4-bone skeletal skinning, and BlendShape expressions/lip-sync.
    #[serde(default, alias = "modelPath")]
    pub model_path: Option<String>,
    /// Optional explicit embedded glTF animation clip name (otherwise auto-matched to timeline action or retargeted from WorldSkeleton).
    #[serde(default, alias = "modelAnimation")]
    pub model_animation: Option<String>,
    /// Optional LLM-directed Anatomical Control Rig keyframes (`turnYawDeg`, `crouch`, `leanForward`,
    /// `chestTwist`, `armL/R`, `legL/R`). When non-empty, drives the full body with strict 1-DOF
    /// anatomical hinges, torso anti-clipping, and 2-bone grounded Foot IK.
    #[serde(default, alias = "controlRigKeys")]
    pub control_rig_keys: Vec<crate::control_rig::ControlRigKeyframe>,
    /// Optional layer composition mode for `controlRigKeys` (`"replace"` default or `"overlay"` over beats).
    #[serde(default, alias = "controlRigLayerMode")]
    pub control_rig_layer_mode: Option<String>,
    /// Optional workspace-relative path to a stateless numerical channel motion JSON (`motions/*.channel.json`).
    #[serde(default, alias = "channelMotionPath")]
    pub channel_motion_path: Option<String>,
    /// Optional inline stateless numerical channel motion document (`ChannelMotionDoc`).
    #[serde(default, alias = "inlineChannelMotion")]
    pub inline_channel_motion: Option<crate::channel_motion::ChannelMotionDoc>,
    /// Optional workspace-relative path to a Blender-Lite 3D accessory `PartSetSpec` JSON (`parts/*.json`).
    #[serde(default, alias = "partSet")]
    pub part_set: Option<String>,
    /// Optional inline Blender-Lite 3D accessory `PartSetSpec` attached to this actor's bones.
    #[serde(default, alias = "inlinePartSet")]
    pub inline_part_set: Option<crate::part_spec::PartSetSpec>,
    /// Optional workspace-relative path to a custom open-authoring `CharacterDef` JSON (`characters/*.json`).
    #[serde(default, alias = "characterDef")]
    pub character_def: Option<String>,
    /// Optional inline open-authoring `CharacterDef` overriding `preset` lookup.
    #[serde(default, alias = "inlineCharacterDef")]
    pub inline_character_def: Option<crate::character_def::CharacterDef>,
    /// Optional workspace-relative path to a `.vrm`/`.glb` `ModelProfileSpec` JSON (`profiles/*.profile.json`).
    #[serde(default, alias = "modelProfile")]
    pub model_profile: Option<String>,
    /// Optional deterministic CPU recolor & UV-decal variant applied to `model_path` without mutating the base model.
    #[serde(default)]
    pub variant: Option<crate::gltf_variant::GltfVariantSpec>,
    /// Optional Blender-Lite skinning mode (`"mannequin"` default or `"unified"` continuous DQS anime base).
    #[serde(default, alias = "skinMode")]
    pub skin_mode: Option<String>,
    /// Optional anime shape-key morphs when `skinMode == "unified"`.
    #[serde(default)]
    pub morphs: Option<crate::unified_anime_base::AnimeMorphSpec>,
    /// Optional workspace-relative path to external `.gltf`/`.glb` skeletal animation clip retargeted via hip-height ratio.
    #[serde(default, alias = "retargetClipPath")]
    pub retarget_clip_path: Option<String>,
    /// Optional active `SkinPreset` ID defined inside `cutoutRig` / `blueprint`.
    #[serde(default, alias = "skinPreset")]
    pub skin_preset: Option<String>,
    /// Optional single-pass OKLab `PaletteSwap` applied to actor sprites/cutout parts/blueprint colors.
    #[serde(default, alias = "paletteSwap")]
    pub palette_swap: Option<crate::part_tree::PaletteSwapSpec>,
    /// Optional generic rig constraint stack evaluated after FK/IK solve (`CopyLocation`,
    /// `CopyRotation`, `LimitLocation`, `LimitRotation`, `TrackTo`, `Floor`, `FollowPath`).
    #[serde(default)]
    pub constraints: Vec<crate::constraints::RigConstraintSpec>,
    /// Optional deterministic cloth mesh simulations attached to this actor.
    #[serde(default, alias = "clothMeshes")]
    pub cloth_meshes: Vec<ClothMeshSceneSpec>,
    /// Optional Spine-style multi-track playback items referencing `MotionClipDef` assets.
    #[serde(default, alias = "animationTracks")]
    pub animation_tracks: Vec<AnimationTrackItemSpec>,
}

fn default_mix_duration() -> f32 {
    0.25
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimationTrackItemSpec {
    #[serde(default)]
    pub track: usize,
    #[serde(default, alias = "clip_path")]
    pub clip_path: Option<String>,
    #[serde(default, alias = "inline_clip")]
    pub inline_clip: Option<crate::motion_clip_def::MotionClipDef>,
    #[serde(default)]
    pub start_sec: f32,
    #[serde(default)]
    pub end_sec: Option<f32>,
    #[serde(default = "default_mix_duration")]
    pub mix_duration: f32,
    #[serde(default = "default_one")]
    pub alpha: f32,
    #[serde(default = "default_one")]
    pub time_scale: f32,
    #[serde(default)]
    pub looped: bool,
    #[serde(default)]
    pub additive: bool,
    #[serde(default = "default_true")]
    pub hold_last: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoneSpringSpec {
    pub bone: String,
    #[serde(default = "default_spring_strength")]
    pub strength: f32,
    #[serde(default = "default_spring_damping")]
    pub damping: f32,
    #[serde(default = "default_spring_max_deg", alias = "maxSwingDeg")]
    pub max_swing_deg: f32,
    #[serde(default = "default_spring_gain")]
    pub gain: f32,
}

fn default_spring_strength() -> f32 {
    0.45
}
fn default_spring_damping() -> f32 {
    0.62
}
fn default_spring_max_deg() -> f32 {
    12.0
}
fn default_spring_gain() -> f32 {
    0.15
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RigPointerSpec {
    pub id: String,
    #[serde(default)]
    pub label: Option<String>,
    /// Parent bone name (e.g. `Head`, `SpineUpper`, `HandL`, `HandR`, `Pelvis`, `FootL`, `FootR`).
    pub bone: String,
    /// Local offset in meters relative to parent bone.
    #[serde(default)]
    pub offset: [f32; 3],
    /// Optional hex color hint for UI dot display (e.g. `#14b8a6`).
    #[serde(default)]
    pub color: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RigAttachmentSpec {
    pub id: String,
    /// Target bone name OR custom pointer id from `actor.pointers`.
    pub target: String,
    /// Relative path inside project workspace to PNG/JPG image (e.g. `img/hero_head.png`).
    pub image: String,
    /// World size `[width_m, height_m]` of the attached 2.5D artwork card.
    #[serde(default = "default_attachment_size")]
    pub size: [f32; 2],
    /// Additional local offset `[x, y, z]` in meters.
    #[serde(default)]
    pub offset: [f32; 3],
    /// If true (default), card faces the camera like a 2.5D sprite; if false, rotates rigidly in 3D with the bone.
    #[serde(default = "default_true")]
    pub billboard: bool,
    /// Extra 2D roll angle in degrees.
    #[serde(default, alias = "rotationDeg")]
    pub rotation_deg: f32,
    /// Optional 2+ bone chain (`["UpperArmR", "ForeArmR"]`, `["Pelvis", "SpineLower", "SpineUpper"]`)
    /// enabling smooth 2.5D Linear Blend Skinning (LBS) deformation across joints instead of a rigid card.
    #[serde(default, alias = "skinBones")]
    pub skin_bones: Vec<String>,
}

fn default_attachment_size() -> [f32; 2] {
    [0.52, 0.52]
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ManualPoseKeyframe {
    pub t: f32,
    /// Optional world-space or actor-relative offset `[x, y, z]` overrides for key IK handles.
    #[serde(default)]
    pub pelvis: Option<[f32; 3]>,
    #[serde(default, alias = "headEulerDeg")]
    pub head_euler_deg: Option<[f32; 3]>,
    #[serde(default, alias = "handL")]
    pub hand_l: Option<[f32; 3]>,
    #[serde(default, alias = "handR")]
    pub hand_r: Option<[f32; 3]>,
    #[serde(default, alias = "footL")]
    pub foot_l: Option<[f32; 3]>,
    #[serde(default, alias = "footR")]
    pub foot_r: Option<[f32; 3]>,
    #[serde(default, alias = "spineEulerDeg")]
    pub spine_euler_deg: Option<[f32; 3]>,
    /// Optional Blender/anime F-Curve preset (`anime_snap`, `anime_anticipation`, `anime_overshoot`, `anime_hold`, `step`).
    #[serde(default)]
    pub ease: Option<String>,
    /// Optional explicit cubic Bézier handles `[x1, y1, x2, y2]` overriding `ease` on transition out of this keyframe.
    #[serde(default)]
    pub bezier: Option<[f32; 4]>,
}

fn default_preset() -> String {
    crate::character_def::CharacterCatalog::load_embedded()
        .default_character
        .clone()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StyleOverride {
    pub skin: Option<String>,
    pub hair: Option<String>,
    pub shirt: Option<String>,
    pub bowtie: Option<String>,
    pub pants: Option<String>,
    pub shoes: Option<String>,
    pub outline: Option<String>,
    pub glasses: Option<bool>,
    #[serde(alias = "hairStyle")]
    pub hair_style: Option<String>,
    /// Open palette slot overrides (`{ "hair": "#ff8844", "hat": "#224466" }`).
    #[serde(default)]
    pub palette: std::collections::HashMap<String, String>,
    /// Open module swaps by category (`{ "hair": "ponytail", "neckwear": "bowtie" }`).
    #[serde(default)]
    pub modules: std::collections::HashMap<String, String>,
    /// Optional style-pack face rendering parameters propagated via `apply_style_pack_to_spec`.
    #[serde(default, alias = "faceStyle", skip_serializing_if = "Option::is_none")]
    pub face_style: Option<crate::world_catalog::StyleFaceSpec>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BeatIntentSpec {
    pub recipe: String,
    #[serde(default)]
    pub params: Option<serde_json::Map<String, serde_json::Value>>,
    #[serde(default, alias = "start_sec")]
    pub start_sec: Option<f32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TimelineBeat {
    pub t: [f32; 2],
    pub actor: String,
    #[serde(default = "default_base_action")]
    pub base: String,
    #[serde(default)]
    pub upper: Option<String>,
    #[serde(default, alias = "upperWeight")]
    pub upper_weight: Option<f32>,
    #[serde(default)]
    pub yaw: Option<f32>,
    #[serde(default, alias = "yawTo")]
    pub yaw_to: Option<f32>,
    #[serde(default, alias = "moveTo")]
    pub move_to: Option<[f32; 3]>,
    /// Optional intermediate 3D waypoints `[x, y, z]` defining a smooth arc-length curved motion path
    /// from the beat's start position through `path_points` to `move_to`.
    #[serde(default, alias = "pathPoints")]
    pub path_points: Option<Vec<[f32; 3]>>,
    /// When true (or automatically when `path_points` is set without an explicit `yaw_to`),
    /// turns the character smoothly along the curved path's tangent direction.
    #[serde(default, alias = "orientToPath")]
    pub orient_to_path: Option<bool>,
    #[serde(default, alias = "targetProp")]
    pub target_prop: Option<String>,
    #[serde(default)]
    pub expr: Option<String>,
    #[serde(default, alias = "lookAt")]
    pub look_at: Option<[f32; 2]>,
    #[serde(default)]
    pub bvh: Option<String>,
    /// Closed-vocabulary motion clip ID validated via `motion_library.json` (`[CHECK]`).
    #[serde(default, alias = "clipId")]
    pub clip_id: Option<String>,
    /// Optional workspace-relative path to an open-authoring `*.motion.json` (`MotionClipDef`).
    #[serde(default, alias = "motionClip")]
    pub motion_clip: Option<String>,
    #[serde(default)]
    pub ease: Option<String>,
    #[serde(default)]
    pub speaking: Option<bool>,
    /// Declarative hand pose for both hands (`relaxed`, `open`, `wave`, `fist`, `grip`, `point`, `peace`, `clasp`).
    #[serde(default, alias = "handPose")]
    pub hand_pose: Option<String>,
    #[serde(default, alias = "handLPose")]
    pub hand_l_pose: Option<String>,
    #[serde(default, alias = "handRPose")]
    pub hand_r_pose: Option<String>,
    #[serde(default, alias = "focusTarget")]
    pub focus_target: Option<String>,
    #[serde(default, alias = "reachProp")]
    pub reach_prop: Option<String>,
    #[serde(default, alias = "reachHand")]
    pub reach_hand: Option<String>,
    /// Optional per-beat stepped F-modifier phase offset in seconds (used with `anime_stepped_fps`).
    #[serde(default, alias = "stepOffset")]
    pub step_offset: Option<f32>,
    /// Optional per-beat 1D fBm Noise F-modifier strength (`0..=0.25`) for subtle alive motion jitter.
    #[serde(default, alias = "noiseStrength")]
    pub noise_strength: Option<f32>,
    /// Optional workspace-relative path to external `.gltf`/`.glb` skeletal animation clip retargeted to actor's model.
    #[serde(default, alias = "retargetClipPath")]
    pub retarget_clip_path: Option<String>,
    /// Optional active `SkinPreset` ID overriding the actor's skin for this timeline beat.
    #[serde(default, alias = "skinPreset")]
    pub skin_preset: Option<String>,
    /// Optional single-pass OKLab `PaletteSwap` overriding or augmenting skin swaps during this beat.
    #[serde(default, alias = "paletteSwap")]
    pub palette_swap: Option<crate::part_tree::PaletteSwapSpec>,
    /// Optional per-beat normalized UV pivots keyed by cutout part ID or slot.
    #[serde(default, alias = "partPivots")]
    pub part_pivots: std::collections::HashMap<String, [f32; 2]>,
    /// Declarative high-level motion recipe overlays compiled into beat-local `ChannelMotionDoc`.
    #[serde(default)]
    pub intent: Vec<BeatIntentSpec>,
}

fn default_base_action() -> String {
    "idle".to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CameraBeat {
    pub t: [f32; 2],
    #[serde(default = "default_cam_mode")]
    pub mode: String,
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default, alias = "targetPos")]
    pub target_pos: Option<[f32; 3]>,
    #[serde(default, alias = "eyePos")]
    pub eye_pos: Option<[f32; 3]>,
    #[serde(default)]
    pub dist: Option<f32>,
    #[serde(default, alias = "distTo")]
    pub dist_to: Option<f32>,
    #[serde(default)]
    pub height: Option<f32>,
    #[serde(default, alias = "angleDeg")]
    pub angle_deg: Option<f32>,
    #[serde(default, alias = "angleToDeg")]
    pub angle_to_deg: Option<f32>,
    #[serde(default)]
    pub fov: Option<f32>,
    #[serde(default, alias = "rollDeg")]
    pub roll_deg: Option<f32>,
    #[serde(default)]
    pub shake: Option<f32>,
    #[serde(default)]
    pub ease: Option<String>,
    /// Optional elevation pitch angle in degrees for `"union_fit"` camera mode (default `8.0`).
    #[serde(default, alias = "pitchDeg")]
    pub pitch_deg: Option<f32>,
    /// Number of evenly-spaced time samples over `[t_start, t_end]` for `"union_fit"` mode (default `24`).
    #[serde(default, alias = "fitSamples")]
    pub fit_samples: Option<usize>,
    /// Normalized viewport border margin in `0.0..=0.4` for `"union_fit"` mode (default `0.08`).
    #[serde(default)]
    pub margin: Option<f32>,
    /// When true, uses orthographic projection instead of perspective foreshortening.
    #[serde(default)]
    pub ortho: Option<bool>,
    /// Optional explicit orthographic world height in meters.
    #[serde(default, alias = "orthoHeight")]
    pub ortho_height: Option<f32>,
}

fn default_cam_mode() -> String {
    "track".to_string()
}

/// Parses `#RRGGBB` or `#RRGGBBAA` hex colors into linear-friendly normalized `[r, g, b, a]` (0..=1).
pub fn parse_hex_rgba(hex: &str, fallback: [f32; 4]) -> [f32; 4] {
    let s = hex.trim().trim_start_matches('#');
    let parse_byte = |range: std::ops::Range<usize>| -> Option<f32> {
        u8::from_str_radix(s.get(range)?, 16)
            .ok()
            .map(|v| v as f32 / 255.0)
    };
    match s.len() {
        6 => match (parse_byte(0..2), parse_byte(2..4), parse_byte(4..6)) {
            (Some(r), Some(g), Some(b)) => [r, g, b, 1.0],
            _ => fallback,
        },
        8 => match (
            parse_byte(0..2),
            parse_byte(2..4),
            parse_byte(4..6),
            parse_byte(6..8),
        ) {
            (Some(r), Some(g), Some(b), Some(a)) => [r, g, b, a],
            _ => fallback,
        },
        _ => fallback,
    }
}

/// Computes a harmonious cool-tinted Ghibli cel shadow color from a base color.
pub fn derive_cel_shadow(base: [f32; 4]) -> [f32; 4] {
    [
        (base[0] * 0.68).clamp(0.0, 1.0),
        (base[1] * 0.67).clamp(0.0, 1.0),
        (base[2] * 0.74 + 0.03).clamp(0.0, 1.0),
        base[3],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_accepts_camel_case_and_snake_case_equally() {
        let camel_json = r##"{
            "version": 1,
            "width": 720,
            "height": 1280,
            "fps": 30,
            "animeSteppedFps": 12,
            "renderProfile": "npr_v2",
            "painterlyStrength": 0.25,
            "stage": {
                "skyTop": "#abc123",
                "groundColor": "#334455",
                "props": [
                    { "id": "b1", "kind": "park_bench", "seatHeight": 0.30 }
                ]
            },
            "actors": [
                {
                    "id": "aria",
                    "preset": "aria",
                    "startPos": [0.1, 0.0, 0.2],
                    "startYaw": 15.0,
                    "hideMannequinBody": false,
                    "partSet": "parts/aria_gear.json",
                    "markerTrackPath": "markers/track.json",
                    "controlRigKeys": [
                        {
                            "t": 0.5,
                            "jumpHeight": 0.42,
                            "shoulderShrugL": 0.7,
                            "handLPose": "peace",
                            "lookAtCamera": true
                        }
                    ]
                }
            ],
            "timeline": [
                { "t": [0.0, 1.5], "actor": "aria", "base": "idle", "handLPose": "wave", "targetProp": "b1", "partPivots": { "head": [0.5, 0.86] } }
            ],
            "camera": [
                { "t": [0.0, 1.5], "mode": "track", "angleDeg": 12.0, "distTo": 2.5 }
            ]
        }"##;
        let film: RigFilmSpec = serde_json::from_str(camel_json).expect("camelCase RigFilmSpec");
        assert_eq!(film.anime_stepped_fps, Some(12));
        assert_eq!(film.render_profile.as_deref(), Some("npr_v2"));
        assert!((film.painterly_strength.unwrap() - 0.25).abs() < 1e-5);
        assert_eq!(
            film.actors[0].part_set.as_deref(),
            Some("parts/aria_gear.json")
        );
        assert_eq!(film.actors[0].control_rig_keys.len(), 1);
        assert!((film.actors[0].control_rig_keys[0].pose.jump_height - 0.42).abs() < 1e-5);
        assert_eq!(film.timeline[0].hand_l_pose.as_deref(), Some("wave"));
        assert_eq!(film.timeline[0].target_prop.as_deref(), Some("b1"));
        assert_eq!(film.timeline[0].part_pivots["head"], [0.5, 0.86]);
        assert_eq!(film.camera[0].angle_deg, Some(12.0));
        assert_eq!(film.camera[0].dist_to, Some(2.5));
    }
}
