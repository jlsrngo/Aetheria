//! Material-Pipe Grammar (GBNF), Selector Matcher, and Transactional Evaluator.
//!
//! Domain-agnostic surface binding language: maps selector predicates (`tag`,
//! `group`, `mat_id`, `part`, `all`) onto compiled `material-core` graphs.

use geometry::core::mesh::PolyMesh;
use crate::{
    validate_graph, CompiledGraph, MaterialGraph, MaterialRef, ParamValue, PresetRegistry,
    SurfaceSample, MATERIAL_IR_VERSION,
};
use serde::de::{self, Deserializer};
use serde::ser::Serializer;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// llama.cpp GBNF grammar constraining LLM output for `MaterialDocument`.
pub const SPEC_MATERIAL_GBNF: &str = include_str!("../../../../grammar/aetheria_material.gbnf");

/// Concise specification prompt (target <= 1500 tokens) describing Material-Pipe JSON.
pub const SPEC_MATERIAL: &str = r#"# Material-Pipe IR Spec (JSON)
Output a JSON object matching `aetheria_material.gbnf`:
{
  "version": 1,
  "materials": { "<id>": <MaterialRef> },
  "bindings": [ { "select": <Selector>, "material": "<id>" | <MaterialRef> } ]
}
MaterialRef:
- Preset ref: { "preset": "<name>", "params": { "<k>": number | [r,g,b] } }
- Inline DAG: { "version": 1, "params": {...}, "nodes": { "<id>": <Op> }, "outputs": { "base_color", "roughness", "metallic", "height", "ao", optional "emissive", "opacity" }, optional "toon": { "shadeShift", "shadeToony", "shadeTint", "rimStrength", "rimPower", "outlineWidth", "surfaceMode": "standard"|"face_sdf"|"anisotropic_strand" }, optional "bake_lighting_into_albedo": false }
Node ops (default 3D object-space coords):
- Sources: const{value}, param{name}, attr{attr: position|normal|uv|axis_height|boundary_dist|curvature|ao|edge_wear|tag_mask|bent_normal|thickness|world_normal|mat_id, tag?}
- Fields: noise{kind: value|perlin|worley|ridged|multifractal|hetero_terrain|wave|gabor|brick, scale, octaves, seed, coord?, space? (object3d|world3d|uv|triplanar)}, warp{coord?, offset, strength, space?}, gradient{input, stops}, stretch{axis, factor, coord?, space?}, wear_mask{kind, level?, softness?, noise_amount?, noise_scale?, seed?, invert?}
- Patterns: stripes{axis?, freq, duty?, softness?, space?}, weave{freq_u, freq_v, ratio?, depth?, space?}, cells{scale, jitter, seed?, mode: f1|f2_minus_f1|cell_id, space?}, sdf{shape, frame, fill, background?, feather?}, repeat{mode: linear|radial|mirror|along_boundary, period, count?, space?}
- Math/Blend: add|mul{a,b}, multiply|screen|overlay{a,b,factor?}, blend{mode,a,b,factor?}, mix{a,b,t}, over{bottom,top,alpha}, height_blend{a,b,height_a,height_b,contrast?}, remap{input,in_min,in_max,out_min?,out_max?}, levels{input,in_low?,in_high?,gamma?,out_low?,out_high?}, clamp{input,min?,max?}, smoothstep{input,edge0,edge1}, pow{input,exp}, invert{input}, threshold{input,cutoff,softness?}
- Full math/vector/color (K-MAT14): math{operation,a,b?,c?,clamp?} (42 ops), vector_math{operation,a,b?,c?,scale?}, vector_rotate{vector,rotation?,angle?,mode?}, separate_xyz{input,component}, combine_xyz{x,y,z}, separate_color{input,component,mode:rgb|hsv|hsl}, combine_color{a,b,c,mode}, hsv_adjust{input,hue,saturation,value,fac?}, bright_contrast{input,bright,contrast}, gamma{input,gamma}, rgb_to_bw{input}, map_range{input,from_min,from_max,to_min?,to_max?,interp:linear|stepped|smoothstep|smootherstep,clamp?}, blackbody{temperature}, wavelength{wavelength}, mix_rotation{a,b,t}, group{name,inputs} with top-level "groups":{name:{inputs,graph,output}}
- Runtime inputs (K-MAT12): fresnel{normal?,ior}, layer_weight{blend,normal?,output:facing|fresnel}, geometry_info{output}, light_path_info{output}, object_info{output}, camera_data{output}, texture_coordinate{output}, tangent_radial{axis,uv_map_tangent?}, attribute{name}, ambient_occlusion{}, wireframe{size_in_pixels?}, strand_info{output}
- Textures (K-MAT13): gradient_texture{coord?,kind,space?}, white_noise{coord?,seed?,space?}, magic_texture{coord?,scale?,distortion?,depth?,space?}, noise4d{perlin?,scale,octaves?,seed?,w,coord?,space?}, image_texture{image:{width,height,pixels,projection?,extension?,interpolation?,srgb?,blend?},coord?,space?}, cells mode adds smooth_f1|distance_to_edge|n_sphere_radius + smoothness
- Curves/perturbation (K-MAT14): float_curve{input,points}, rgb_curves|vector_curves{input,curves:[[x,y]]x3}, bump{height,strength,distance,normal?}, normal_map{color,strength,normal?,space:tangent|object|world}, displacement{height,mid_level,scale}, vector_displacement{height,dir?,mid_level,scale}
- Closures (K-MAT9/10/11/16): principled|open_pbr{base_color,...}, diffuse|glossy|glass|refraction|specular{color,distribution?,roughness?,ior?}, toon{color,kind:diffuse|glossy,size,smooth}, translucent|transparent|sheen{color}, emission{color,strength?}, holdout{}, fiber_bsdf|principled_fiber{color,...}, ray_portal{}, mix_shader{fac,a,b}, add_shader{a,b}, volume_principled|volume_absorption|volume_scatter{color,density,...}, volume_coefficients{absorption,scattering,anisotropy?}, volume_info{output,color?,density?}, shader_to_rgb{input}, raycast{output}, light_info{output}, normal_dot{a,b}
- World/Light (K-MAT20): graph "context":"object"|"world"|"light"; sky_texture{model:preetham,sun_elevation,sun_rotation,turbidity?,coord?} (nishita/hosek_wilkie rejected with [CHECK]), light_falloff{kind:quadratic|linear|constant,strength,distance}, ies_light{profile:[candela..],direction?}, background{color,strength}, output_aov{input,name} (+ outputs.aovs map)
Selectors: "all" | {"tag":"..."} | {"group":"..."} | {"mat_id":"..."} | {"part":"..."}. Exact match only; unbound parts retain solid Forma material."#;

/// Exact predicate selecting target faces or parts without heuristic matching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BindingSelector {
    Tag { tag: String },
    Group { group: String },
    MatId { mat_id: String },
    Part { part: String },
    All,
}

impl BindingSelector {
    fn key_signature(&self) -> String {
        match self {
            BindingSelector::Tag { tag } => format!("tag:{tag}"),
            BindingSelector::Group { group } => format!("group:{group}"),
            BindingSelector::MatId { mat_id } => format!("mat_id:{mat_id}"),
            BindingSelector::Part { part } => format!("part:{part}"),
            BindingSelector::All => "all".to_string(),
        }
    }

    fn validate(&self, path: &str) -> Result<(), String> {
        match self {
            BindingSelector::Tag { tag } if tag.trim().is_empty() => {
                Err(format!("[CHECK] {path}.tag: empty selector value"))
            }
            BindingSelector::Group { group } if group.trim().is_empty() => {
                Err(format!("[CHECK] {path}.group: empty selector value"))
            }
            BindingSelector::MatId { mat_id } if mat_id.trim().is_empty() => {
                Err(format!("[CHECK] {path}.mat_id: empty selector value"))
            }
            BindingSelector::Part { part } if part.trim().is_empty() => {
                Err(format!("[CHECK] {path}.part: empty selector value"))
            }
            _ => Ok(()),
        }
    }
}

impl Serialize for BindingSelector {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        match self {
            BindingSelector::All => serializer.serialize_str("all"),
            BindingSelector::Tag { tag } => {
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry("tag", tag)?;
                map.end()
            }
            BindingSelector::Group { group } => {
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry("group", group)?;
                map.end()
            }
            BindingSelector::MatId { mat_id } => {
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry("mat_id", mat_id)?;
                map.end()
            }
            BindingSelector::Part { part } => {
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry("part", part)?;
                map.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for BindingSelector {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let val = serde_json::Value::deserialize(deserializer)?;
        match val {
            serde_json::Value::String(s) if s == "all" => Ok(BindingSelector::All),
            serde_json::Value::Object(map) => {
                if map.len() != 1 {
                    return Err(de::Error::custom(
                        "selector object must contain exactly one key ('tag', 'group', 'mat_id', or 'part')",
                    ));
                }
                let (k, v) = map.into_iter().next().expect("checked len == 1");
                let s = v.as_str().ok_or_else(|| {
                    de::Error::custom(format!("selector '{k}' value must be a string"))
                })?;
                match k.as_str() {
                    "tag" => Ok(BindingSelector::Tag { tag: s.to_string() }),
                    "group" => Ok(BindingSelector::Group {
                        group: s.to_string(),
                    }),
                    "mat_id" | "mat" => Ok(BindingSelector::MatId {
                        mat_id: s.to_string(),
                    }),
                    "part" => Ok(BindingSelector::Part {
                        part: s.to_string(),
                    }),
                    other => Err(de::Error::custom(format!(
                        "unknown selector key '{other}' (expected tag/group/mat_id/part)"
                    ))),
                }
            }
            _ => Err(de::Error::custom(
                "selector must be \"all\" or { \"tag\"|\"group\"|\"mat_id\"|\"part\": \"...\" }",
            )),
        }
    }
}

/// Target material resolved by a [`BindingRule`]: either a named entry in `materials` or an inline [`MaterialRef`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
#[allow(clippy::large_enum_variant)]
pub enum BindingTarget {
    Name(String),
    Inline(MaterialRef),
}

/// Maps a [`BindingSelector`] to a material ID or inline material definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BindingRule {
    #[serde(alias = "match")]
    pub select: BindingSelector,
    pub material: BindingTarget,
}

fn default_doc_version() -> u32 {
    0
}

/// Serializable Material-Pipe document (`version`, `materials`, `bindings`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialDocument {
    #[serde(default = "default_doc_version")]
    pub version: u32,
    #[serde(default)]
    pub materials: BTreeMap<String, MaterialRef>,
    #[serde(default)]
    pub bindings: Vec<BindingRule>,
}

/// Transactional runtime material system holding named graphs, compiled plans, and bindings.
#[derive(Debug, Clone, Default)]
pub struct MaterialSystem {
    pub materials: BTreeMap<String, MaterialRef>,
    pub compiled: BTreeMap<String, CompiledGraph>,
    pub bindings: Vec<BindingRule>,
}

impl MaterialSystem {
    pub fn new() -> Self {
        Self::default()
    }

    /// Deterministic FNV-1a state hash for rollback and reproducibility verification.
    pub fn state_hash(&self) -> u64 {
        let canonical_mats = serde_json::to_vec(&self.materials).unwrap_or_default();
        let canonical_binds = serde_json::to_vec(&self.bindings).unwrap_or_default();
        let mut h = 0xcbf29ce484222325u64;
        for b in canonical_mats
            .into_iter()
            .chain(std::iter::once(0xff))
            .chain(canonical_binds)
        {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        h
    }
}

/// Summary observation emitted after a committed `eval_material_doc` transaction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MaterialObservation {
    pub material_count: usize,
    pub binding_count: usize,
    pub material_ids: Vec<String>,
    pub state_hash: u64,
}

/// Resolved binding ready for baking onto a mesh, including parameter override provenance.
#[derive(Debug, Clone)]
pub struct ResolvedBinding {
    pub material_id: String,
    pub explicit_params: BTreeSet<String>,
    pub graph: MaterialGraph,
    pub compiled: CompiledGraph,
}

fn ensure_check(path: &str, err: String) -> String {
    if err.trim_start().starts_with("[CHECK]") {
        err
    } else {
        format!("[CHECK] {path}: {err}")
    }
}

fn explicit_param_keys(mref: &MaterialRef) -> BTreeSet<String> {
    match mref {
        MaterialRef::Preset { params, .. } => params.keys().cloned().collect(),
        MaterialRef::Inline(g) => g.params.keys().cloned().collect(),
    }
}

/// Parses, validates, compiles, and transactionally commits a JSON `MaterialDocument`.
/// On any parse or semantic error, `sys` is rolled back untouched and returns `[CHECK] <path>: ...`.
pub fn eval_material_doc(
    sys: &mut MaterialSystem,
    registry: &PresetRegistry,
    json_src: &str,
) -> Result<MaterialObservation, String> {
    if json_src.trim().is_empty() {
        return Err("[CHECK] doc: empty MaterialDocument input".into());
    }
    let doc: MaterialDocument = serde_json::from_str(json_src)
        .map_err(|e| format!("[CHECK] doc.parse: invalid JSON: {e}"))?;

    if doc.version != MATERIAL_IR_VERSION {
        return Err(format!(
            "[CHECK] doc.version: expected {}, got {}",
            MATERIAL_IR_VERSION, doc.version
        ));
    }
    if doc.materials.is_empty() && doc.bindings.is_empty() {
        return Err("[CHECK] doc: document must define materials or bindings".into());
    }

    let mut working = sys.clone();

    for (id, mref) in &doc.materials {
        let path = format!("doc.materials.{id}");
        if id.trim().is_empty() {
            return Err(format!(
                "[CHECK] {path}: material identifier cannot be empty"
            ));
        }
        let compiled = registry
            .compile_ref(mref, &path, &BTreeMap::new())
            .map_err(|e| ensure_check(&path, e))?;
        // Dry-run one sample to ensure runtime ops and constant expressions evaluate cleanly
        let _probe = compiled.evaluate(&SurfaceSample::default());
        working.materials.insert(id.clone(), mref.clone());
        working.compiled.insert(id.clone(), compiled);
    }

    for (idx, rule) in doc.bindings.iter().enumerate() {
        let path = format!("doc.bindings[{idx}]");
        rule.select.validate(&format!("{path}.select"))?;
        match &rule.material {
            BindingTarget::Name(id) => {
                if id.trim().is_empty() {
                    return Err(format!(
                        "[CHECK] {path}.material: material identifier cannot be empty"
                    ));
                }
                if !working.compiled.contains_key(id) {
                    return Err(format!(
                        "[CHECK] {path}.material: unknown material '{id}'"
                    ));
                }
            }
            BindingTarget::Inline(mref) => {
                let mpath = format!("{path}.material");
                let compiled = registry
                    .compile_ref(mref, &mpath, &BTreeMap::new())
                    .map_err(|e| ensure_check(&mpath, e))?;
                let _probe = compiled.evaluate(&SurfaceSample::default());
            }
        }

        let sig = rule.select.key_signature();
        if let Some(existing) = working
            .bindings
            .iter_mut()
            .find(|r| r.select.key_signature() == sig)
        {
            *existing = rule.clone();
        } else {
            working.bindings.push(rule.clone());
        }
    }

    *sys = working;
    Ok(MaterialObservation {
        material_count: sys.materials.len(),
        binding_count: sys.bindings.len(),
        material_ids: sys.materials.keys().cloned().collect(),
        state_hash: sys.state_hash(),
    })
}

fn selector_specificity(sel: &BindingSelector) -> u8 {
    match sel {
        BindingSelector::Tag { .. } => 0,
        BindingSelector::Part { .. } => 1,
        BindingSelector::MatId { .. } => 2,
        BindingSelector::Group { .. } => 3,
        BindingSelector::All => 4,
    }
}

fn selector_matches(
    sel: &BindingSelector,
    mesh: &PolyMesh,
    part_name: Option<&str>,
    group: Option<&str>,
) -> bool {
    match sel {
        BindingSelector::Tag { tag } => mesh.faces.iter().any(|f| f.has_tag(tag)),
        BindingSelector::MatId { mat_id } => mesh.faces.iter().any(|f| {
            let slot_match = f.mat_id.to_string() == *mat_id;
            let name_match = mesh
                .materials
                .get(f.mat_id as usize)
                .map(|m| m.name == *mat_id)
                .unwrap_or(false);
            slot_match || name_match
        }),
        BindingSelector::Part { part } => part_name == Some(part.as_str()),
        BindingSelector::Group { group: g } => group == Some(g.as_str()),
        BindingSelector::All => true,
    }
}

/// Resolves the highest-specificity matching binding (`Tag` > `Part` > `MatId` > `Group` > `All`)
/// for `(mesh, part_name, group)` without heuristic substring inspection.
pub fn resolve_binding(
    sys: &MaterialSystem,
    registry: &PresetRegistry,
    mesh: &PolyMesh,
    part_name: Option<&str>,
    group: Option<&str>,
    fallback_overrides: &BTreeMap<String, ParamValue>,
) -> Result<Option<ResolvedBinding>, String> {
    let mut best: Option<(u8, usize, &BindingRule)> = None;
    for (idx, rule) in sys.bindings.iter().enumerate() {
        if !selector_matches(&rule.select, mesh, part_name, group) {
            continue;
        }
        let spec = selector_specificity(&rule.select);
        match best {
            None => best = Some((spec, idx, rule)),
            Some((b_spec, _, _)) if spec < b_spec => best = Some((spec, idx, rule)),
            _ => {}
        }
    }

    let Some((_, idx, rule)) = best else {
        return Ok(None);
    };

    let (mat_id, mref, path) = match &rule.material {
        BindingTarget::Name(id) => {
            let mref = sys.materials.get(id).ok_or_else(|| {
                format!("[CHECK] bindings[{idx}].material: unknown material '{id}'")
            })?;
            (id.clone(), mref, format!("materials.{id}"))
        }
        BindingTarget::Inline(mref) => (
            format!("inline_{idx}"),
            mref,
            format!("bindings[{idx}].material"),
        ),
    };

    let explicit = explicit_param_keys(mref);
    let mut merged_overrides = BTreeMap::new();
    for (k, v) in fallback_overrides {
        if !explicit.contains(k) {
            merged_overrides.insert(k.clone(), *v);
        }
    }
    let graph = registry
        .resolve_ref(mref, &path, &merged_overrides)
        .map_err(|e| ensure_check(&path, e))?;
    validate_graph(&graph, &path)?;
    let compiled = CompiledGraph::compile(&graph, &path)?;

    Ok(Some(ResolvedBinding {
        material_id: mat_id,
        explicit_params: explicit,
        graph,
        compiled,
    }))
}

/// One resolved per-face material region partitioned by face-level `Tag` / `MatId` / `Part` / `Group` / `All` selectors (F-24).
#[derive(Debug, Clone)]
pub struct FaceMaterialRegion {
    pub material_id: String,
    pub face_indices: Vec<usize>,
    pub binding: ResolvedBinding,
}

fn selector_matches_face(
    sel: &BindingSelector,
    mesh: &PolyMesh,
    face_idx: usize,
    part_name: Option<&str>,
    group: Option<&str>,
) -> bool {
    let Some(face) = mesh.faces.get(face_idx) else {
        return false;
    };
    match sel {
        BindingSelector::Tag { tag } => face.has_tag(tag),
        BindingSelector::MatId { mat_id } => {
            let slot_match = face.mat_id.to_string() == *mat_id;
            let name_match = mesh
                .materials
                .get(face.mat_id as usize)
                .map(|m| m.name == *mat_id)
                .unwrap_or(false);
            slot_match || name_match
        }
        BindingSelector::Part { part } => part_name == Some(part.as_str()),
        BindingSelector::Group { group: g } => group == Some(g.as_str()),
        BindingSelector::All => true,
    }
}

/// Resolves per-face bindings across `mesh.faces` with specificity `Tag > Part > MatId > Group > All` (F-24).
/// Returns deterministic regions grouped by matched binding rule, preserving rule order.
pub fn resolve_face_bindings(
    sys: &MaterialSystem,
    registry: &PresetRegistry,
    mesh: &PolyMesh,
    part_name: Option<&str>,
    group: Option<&str>,
    fallback_overrides: &BTreeMap<String, ParamValue>,
) -> Result<Vec<FaceMaterialRegion>, String> {
    let mut by_rule: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for fi in 0..mesh.faces.len() {
        let mut best: Option<(u8, usize)> = None;
        for (idx, rule) in sys.bindings.iter().enumerate() {
            if !selector_matches_face(&rule.select, mesh, fi, part_name, group) {
                continue;
            }
            let spec = selector_specificity(&rule.select);
            match best {
                None => best = Some((spec, idx)),
                Some((b_spec, _)) if spec < b_spec => best = Some((spec, idx)),
                _ => {}
            }
        }
        if let Some((_, rule_idx)) = best {
            by_rule.entry(rule_idx).or_default().push(fi);
        }
    }

    let mut out = Vec::with_capacity(by_rule.len());
    for (idx, face_indices) in by_rule {
        let rule = &sys.bindings[idx];
        let (mat_id, mref, path) = match &rule.material {
            BindingTarget::Name(id) => {
                let mref = sys.materials.get(id).ok_or_else(|| {
                    format!("[CHECK] bindings[{idx}].material: unknown material '{id}'")
                })?;
                (id.clone(), mref, format!("materials.{id}"))
            }
            BindingTarget::Inline(mref) => (
                format!("inline_{idx}"),
                mref,
                format!("bindings[{idx}].material"),
            ),
        };
        let explicit = explicit_param_keys(mref);
        let mut merged_overrides = BTreeMap::new();
        for (k, v) in fallback_overrides {
            if !explicit.contains(k) {
                merged_overrides.insert(k.clone(), *v);
            }
        }
        let graph = registry
            .resolve_ref(mref, &path, &merged_overrides)
            .map_err(|e| ensure_check(&path, e))?;
        validate_graph(&graph, &path)?;
        let compiled = CompiledGraph::compile(&graph, &path)?;
        out.push(FaceMaterialRegion {
            material_id: mat_id.clone(),
            face_indices,
            binding: ResolvedBinding {
                material_id: mat_id,
                explicit_params: explicit,
                graph,
                compiled,
            },
        });
    }
    Ok(out)
}

/// Discovers and loads an optional `<fixture>.material.json` sidecar adjacent to a `.forma` path.
pub fn load_sidecar_material_system(
    forma_path: &std::path::Path,
    registry: &PresetRegistry,
) -> Result<Option<MaterialSystem>, String> {
    let sidecar = forma_path.with_extension("material.json");
    if !sidecar.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&sidecar).map_err(|e| {
        format!(
            "[CHECK] sidecar '{}': failed to read: {e}",
            sidecar.display()
        )
    })?;
    let mut sys = MaterialSystem::new();
    eval_material_doc(&mut sys, registry, &text)?;
    Ok(Some(sys))
}
