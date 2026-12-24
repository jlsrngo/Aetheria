use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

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
    #[serde(default)]
    pub normal: Option<NodeInput>,
    #[serde(default)]
    pub aovs: std::collections::BTreeMap<String, NodeInput>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShaderContext {
    #[default]
    Object,
    World,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GlossyDistribution {
    #[default]
    Ggx,
    Beckmann,
    AshikhminShirley,
    MultiGgx,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToonKind {
    #[default]
    Diffuse,
    Glossy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkyModel {
    #[default]
    Preetham,
    Nishita,
    HosekWilkie,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LightFalloffKind {
    #[default]
    Quadratic,
    Linear,
    Constant,
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VolumeInfoOutput {
    #[default]
    Color,
    Density,
    Flame,
    Temperature,
}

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
    #[serde(default)]
    pub context: ShaderContext,
    #[serde(default)]
    pub groups: BTreeMap<String, NodeGroupDef>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeGroupDef {
    pub inputs: Vec<String>,
    pub graph: Box<MaterialGraph>,
    pub output: String,
}

fn default_version() -> u32 {
    MATERIAL_IR_VERSION
}

impl MaterialGraph {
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
#[expect(clippy::large_enum_variant, reason = "hot-path enum kept inline to avoid per-item heap indirection")]
pub enum MaterialRef {
    Preset {
        preset: String,
        #[serde(default)]
        params: BTreeMap<String, ParamValue>,
    },
    Inline(MaterialGraph),
}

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

pub(super) fn default_bevel_samples() -> u32 {
    4
}
