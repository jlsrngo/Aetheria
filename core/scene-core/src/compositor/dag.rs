//! True branching compositor DAG (`scene_core::compositor::dag`, kernel K-CMP1.1).
//!
//! Evolves the linear `super::nodes::CompositorGraph` chain into a free-form
//! DAG with typed sockets (`Float`/`Color`/`Vector`/`Image`, mirroring
//! Blender's compositor socket taxonomy at pin `065ab41f`), deterministic
//! topological evaluation, and `[CHECK]`-prefixed validation errors for
//! duplicate ids, unknown nodes/sockets, socket-type mismatches, multiple
//! drivers, cycles, and missing inputs. This is the CPU Float32 evaluator;
//! the GPU Viewport Compositor backend lands in K-CMP1.3 (`core/render-gpu`),
//! and node groups / repeat zones / closure bundles in K-CMP1.2.
//!
//! Image kernels delegate to `super::nodes::apply_node` so the numeric
//! definitions stay single-sourced in `nodes.rs`; the legacy linear
//! `CompositorGraph` API is unchanged (additive API only).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::nodes::{apply_node, CompNode, FloatImage};
use super::AovChannel;

/// Typed DAG socket category (Blender compositor socket types).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SocketType {
    Float,
    Color,
    Vector,
    Image,
}

impl SocketType {
    pub fn name(self) -> &'static str {
        match self {
            Self::Float => "float",
            Self::Color => "color",
            Self::Vector => "vector",
            Self::Image => "image",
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
}

impl DagValue {
    pub fn socket_type(&self) -> SocketType {
        match self {
            Self::Float(_) => SocketType::Float,
            Self::Color(_) => SocketType::Color,
            Self::Vector(_) => SocketType::Vector,
            Self::Image(_) => SocketType::Image,
        }
    }

    pub fn as_image(&self) -> Option<&FloatImage> {
        match self {
            Self::Image(img) => Some(img),
            _ => None,
        }
    }
}

fn default_mix_factor() -> f32 {
    0.5
}

/// DAG node kinds available in K-CMP1.1: AOV/constant sources, the six
/// existing image kernels re-expressed with explicit sockets, and the
/// pass-through `Viewer` sink. Full input/glare/keying suites are
/// K-CMP2..K-CMP7.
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
}

impl DagNodeKind {
    /// Named input sockets with their types (central socket registry).
    pub fn input_sockets(&self) -> &'static [(&'static str, SocketType)] {
        match self {
            Self::AovImageInput { .. }
            | Self::ValueInput { .. }
            | Self::ColorInput { .. }
            | Self::VectorInput { .. } => &[],
            Self::Blur { .. }
            | Self::DilateErode { .. }
            | Self::ColorBalance { .. }
            | Self::BrightContrast { .. }
            | Self::Viewer => &[("image", SocketType::Image)],
            Self::Mix { .. } => &[
                ("image_a", SocketType::Image),
                ("image_b", SocketType::Image),
                ("factor", SocketType::Float),
            ],
            Self::MaskMultiply => &[
                ("image", SocketType::Image),
                ("mask", SocketType::Image),
            ],
        }
    }

    /// Named output sockets with their types (central socket registry).
    pub fn output_sockets(&self) -> &'static [(&'static str, SocketType)] {
        match self {
            Self::AovImageInput { .. } => &[("image", SocketType::Image)],
            Self::ValueInput { .. } => &[("value", SocketType::Float)],
            Self::ColorInput { .. } => &[("color", SocketType::Color)],
            Self::VectorInput { .. } => &[("vector", SocketType::Vector)],
            Self::Blur { .. }
            | Self::DilateErode { .. }
            | Self::ColorBalance { .. }
            | Self::BrightContrast { .. }
            | Self::Mix { .. }
            | Self::MaskMultiply
            | Self::Viewer => &[("image", SocketType::Image)],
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

impl CompositorDag {
    fn node_by_id<'a>(&'a self, id: &str) -> Option<&'a DagNode> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// Validates ids, link endpoints, socket existence/types, single-driver
    /// inputs, and acyclicity. All errors carry the `[CHECK]` prefix.
    pub fn validate(&self) -> Result<(), String> {
        let mut ids: HashSet<&str> = HashSet::new();
        for node in &self.nodes {
            if !ids.insert(node.id.as_str()) {
                return Err(format!(
                    "[CHECK] Compositor DAG duplicate node id '{}'",
                    node.id
                ));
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
                .find(|(name, _)| *name == link.from_socket)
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
                .find(|(name, _)| *name == link.to_socket)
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
        self.validate()?;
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

        for id in &order {
            let node = self.node_by_id(id).expect("order comes from own nodes");
            let out: Vec<(&'static str, DagValue)> = match &node.kind {
                DagNodeKind::AovImageInput { channel } => {
                    let img = inputs.get(channel).cloned().ok_or_else(|| {
                        format!(
                            "[CHECK] Compositor DAG node '{}' missing AOV input {:?}",
                            node.id, channel
                        )
                    })?;
                    vec![("image", DagValue::Image(img))]
                }
                DagNodeKind::ValueInput { value } => {
                    ensure_finite(&node.id, "float", &[*value])?;
                    vec![("value", DagValue::Float(*value))]
                }
                DagNodeKind::ColorInput { color } => {
                    ensure_finite(&node.id, "color", color)?;
                    vec![("color", DagValue::Color(*color))]
                }
                DagNodeKind::VectorInput { vector } => {
                    ensure_finite(&node.id, "vector", vector)?;
                    vec![("vector", DagValue::Vector(*vector))]
                }
                DagNodeKind::Blur { radius } => {
                    let img = resolve_image(&values, &node.id, "image")?;
                    let empty = BTreeMap::new();
                    let out = apply_node(&img, &CompNode::Blur { radius: *radius }, &empty)?;
                    vec![("image", DagValue::Image(out))]
                }
                DagNodeKind::DilateErode { iterations, erode } => {
                    let img = resolve_image(&values, &node.id, "image")?;
                    let empty = BTreeMap::new();
                    let out = apply_node(
                        &img,
                        &CompNode::DilateErode {
                            iterations: *iterations,
                            erode: *erode,
                        },
                        &empty,
                    )?;
                    vec![("image", DagValue::Image(out))]
                }
                DagNodeKind::ColorBalance { lift, gamma, gain } => {
                    let img = resolve_image(&values, &node.id, "image")?;
                    let empty = BTreeMap::new();
                    let out = apply_node(
                        &img,
                        &CompNode::ColorBalance {
                            lift: *lift,
                            gamma: *gamma,
                            gain: *gain,
                        },
                        &empty,
                    )?;
                    vec![("image", DagValue::Image(out))]
                }
                DagNodeKind::BrightContrast {
                    brightness,
                    contrast,
                } => {
                    let img = resolve_image(&values, &node.id, "image")?;
                    let empty = BTreeMap::new();
                    let out = apply_node(
                        &img,
                        &CompNode::BrightContrast {
                            brightness: *brightness,
                            contrast: *contrast,
                        },
                        &empty,
                    )?;
                    vec![("image", DagValue::Image(out))]
                }
                DagNodeKind::Mix { factor } => {
                    let a = resolve_image(&values, &node.id, "image_a")?;
                    let b = resolve_image(&values, &node.id, "image_b")?;
                    let f = match incoming.get(&(node.id.clone(), "factor".to_string())) {
                        Some(_) => match resolve(&values, &node.id, "factor")? {
                            DagValue::Float(v) => v,
                            other => {
                                return Err(format!(
                                    "[CHECK] Compositor DAG node '{}' input 'factor' expected float, got {}",
                                    node.id,
                                    other.socket_type().name()
                                ))
                            }
                        },
                        None => *factor,
                    };
                    // Single numeric source: reuse the linear mix kernel with
                    // the second input staged under a scratch AOV key.
                    let mut staged = BTreeMap::new();
                    staged.insert(AovChannel::Specular, b);
                    let out = apply_node(
                        &a,
                        &CompNode::MixWith {
                            secondary: AovChannel::Specular,
                            factor: f,
                        },
                        &staged,
                    )?;
                    vec![("image", DagValue::Image(out))]
                }
                DagNodeKind::MaskMultiply => {
                    let img = resolve_image(&values, &node.id, "image")?;
                    let mask = resolve_image(&values, &node.id, "mask")?;
                    let mut staged = BTreeMap::new();
                    staged.insert(AovChannel::Depth, mask);
                    let out = apply_node(
                        &img,
                        &CompNode::MaskMultiply {
                            mask: AovChannel::Depth,
                        },
                        &staged,
                    )?;
                    vec![("image", DagValue::Image(out))]
                }
                DagNodeKind::Viewer => {
                    let img = resolve_image(&values, &node.id, "image")?;
                    vec![("image", DagValue::Image(img))]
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
}
