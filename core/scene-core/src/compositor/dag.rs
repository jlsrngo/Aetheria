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

use super::file_output::{write_file_outputs, FileOutputFormat, FileSlot};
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
    /// Separable box blur (`image` in/out), delegated to `CompNode::Blur`.
    Blur { radius: usize },
    /// Max/min filter (`image` in/out), delegated to `CompNode::DilateErode`.
    DilateErode { iterations: usize, erode: bool },
    /// Lift/gamma/gain (`image` in/out), delegated to `CompNode::ColorBalance`.
    ColorBalance {
        lift: [f32; 3],
        gamma: [f32; 3],
        gain: [f32; 3],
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
            | Self::GroupInput { .. } => Vec::new(),
            Self::Blur { .. }
            | Self::DilateErode { .. }
            | Self::ColorBalance { .. }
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

/// Named render-pass name for a legacy `AovChannel` (K-CMP2.1 plumbing:
/// the context passes map is keyed by these names).
fn aov_pass_name(channel: AovChannel) -> &'static str {
    match channel {
        AovChannel::Combined => "Combined",
        AovChannel::Depth => "Depth",
        AovChannel::Normal => "Normal",
        AovChannel::ObjectMask => "ObjectMask",
        AovChannel::Specular => "Specular",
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
                DagNodeKind::Blur { radius } => {
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = match backend {
                        DagEvalBackend::Cpu => {
                            let empty = BTreeMap::new();
                            apply_node(&img, &CompNode::Blur { radius: *radius }, &empty)?
                        }
                        DagEvalBackend::Gpu => {
                            gpu_image(GpuImageOp::Blur { radius: *radius as u32 }, &img, None)?
                        }
                    };
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::DilateErode { iterations, erode } => {
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = match backend {
                        DagEvalBackend::Cpu => {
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
                        DagEvalBackend::Gpu => gpu_image(
                            GpuImageOp::DilateErode {
                                iterations: *iterations as u32,
                                erode: *erode,
                            },
                            &img,
                            None,
                        )?,
                    };
                    vec![("image".to_string(), DagValue::Image(out))]
                }
                DagNodeKind::ColorBalance { lift, gamma, gain } => {
                    let img = resolve_image(&values, &node.id, "image")?;
                    let out = match backend {
                        DagEvalBackend::Cpu => {
                            let empty = BTreeMap::new();
                            apply_node(
                                &img,
                                &CompNode::ColorBalance {
                                    lift: *lift,
                                    gamma: *gamma,
                                    gain: *gain,
                                },
                                &empty,
                            )?
                        }
                        DagEvalBackend::Gpu => gpu_image(
                            GpuImageOp::ColorBalance {
                                lift: *lift,
                                gamma: *gamma,
                                gain: *gain,
                            },
                            &img,
                            None,
                        )?,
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
        let ctx = DagEvalContext {
            frame: 0,
            time_s: 0.0,
            passes: BTreeMap::from([(
                "Combined".to_string(),
                FloatImage::from_rgba8(width, height, rgba)?,
            )]),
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
                kind: DagNodeKind::Blur { radius: 1 },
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
                    kind: DagNodeKind::Blur { radius: 1 },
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
                    kind: DagNodeKind::Blur { radius: 1 },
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
                kind: DagNodeKind::Blur { radius: 1 },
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
                    kind: DagNodeKind::Blur { radius: 1 },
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
                    kind: DagNodeKind::Blur { radius: 1 },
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
                        kind: DagNodeKind::Blur { radius: 1 },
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
                    kind: DagNodeKind::Blur { radius: 1 },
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
                    kind: DagNodeKind::Blur { radius: 1 },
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
                    kind: DagNodeKind::Blur { radius: 1 },
                },
                DagNode {
                    id: "grade".into(),
                    kind: DagNodeKind::ColorBalance {
                        lift: [0.05, 0.0, -0.02],
                        gamma: [1.1, 1.0, 0.9],
                        gain: [1.05, 1.0, 0.95],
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
}
