//! Compositor File Output sink (`scene_core::compositor::file_output`,
//! kernel K-CMP1.2b).
//!
//! Writes evaluated DAG images to disk during evaluation (Blender
//! File Output semantics): `Png` slots each write one PNG file at their
//! own path (RGBA8 via the `image` crate), while all `Exr` slots combine
//! into a single multi-layer OpenEXR file at the node's `exr_path`
//! (one RGBA f32 layer per slot, layer name = slot name, encoded with
//! the pure-Rust `exr` crate). Parent directories are created as needed.
//! Writes are direct (not atomic tmp+rename): crash-safe atomic writes
//! belong to the production render queue (Workflow K-WF14), not this node.
//! Frame-number path templating (`{frame}` padding) is deferred with the
//! animation/VSE wiring (K-CMP14/K-CMP18).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

use super::nodes::FloatImage;

/// Per-slot output encoding.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileOutputFormat {
    #[default]
    Png,
    Exr,
}

/// One File Output slot: input image named `name` (also the EXR layer
/// name) written according to `format` (`path` for PNG slots).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileSlot {
    pub name: String,
    #[serde(default)]
    pub format: FileOutputFormat,
    pub path: String,
}

fn ensure_parent_dir(node_id: &str, path: &str) -> Result<(), String> {
    if let Some(parent) = Path::new(path).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| {
                format!("[CHECK] Compositor DAG node '{node_id}' cannot create output directory '{}': {e}", parent.display())
            })?;
        }
    }
    Ok(())
}

fn write_png_slot(node_id: &str, slot: &FileSlot, img: &FloatImage) -> Result<(), String> {
    ensure_parent_dir(node_id, &slot.path)?;
    let rgba = img.to_rgba8();
    let buffer = image::RgbaImage::from_raw(img.width, img.height, rgba).ok_or_else(|| {
        format!(
            "[CHECK] Compositor DAG node '{node_id}' slot '{}' image dimensions {}x{} invalid",
            slot.name, img.width, img.height
        )
    })?;
    buffer
        .save_with_format(&slot.path, image::ImageFormat::Png)
        .map_err(|e| {
            format!(
                "[CHECK] Compositor DAG node '{node_id}' slot '{}' PNG write to '{}' failed: {e}",
                slot.name, slot.path
            )
        })
}

/// Writes all resolved slot images. `images` maps slot name to image;
/// every slot must be present (the DAG evaluator resolves inputs first).
pub(crate) fn write_file_outputs(
    node_id: &str,
    slots: &[FileSlot],
    exr_path: Option<&str>,
    images: &BTreeMap<String, FloatImage>,
) -> Result<(), String> {
    for slot in slots {
        if slot.format == FileOutputFormat::Png {
            let img = images.get(&slot.name).ok_or_else(|| {
                format!(
                    "[CHECK] Compositor DAG node '{node_id}' slot '{}' has no resolved image",
                    slot.name
                )
            })?;
            write_png_slot(node_id, slot, img)?;
        }
    }

    let exr_slots: Vec<&FileSlot> = slots
        .iter()
        .filter(|s| s.format == FileOutputFormat::Exr)
        .collect();
    if exr_slots.is_empty() {
        return Ok(());
    }
    let exr_path = exr_path
        .filter(|p| !p.is_empty())
        .ok_or_else(|| {
            format!(
                "[CHECK] Compositor DAG node '{node_id}' has EXR slots but no exr_path"
            )
        })?;
    let mut size: Option<(u32, u32)> = None;
    for slot in &exr_slots {
        let img = images.get(&slot.name).ok_or_else(|| {
            format!(
                "[CHECK] Compositor DAG node '{node_id}' slot '{}' has no resolved image",
                slot.name
            )
        })?;
        match size {
            None => size = Some((img.width, img.height)),
            Some((w, h)) if w != img.width || h != img.height => {
                return Err(format!(
                    "[CHECK] Compositor DAG node '{node_id}' EXR layer '{}' dimensions {}x{} differ from {}x{}",
                    slot.name, img.width, img.height, w, h
                ));
            }
            _ => {}
        }
    }
    let (width, height) = size.expect("at least one EXR slot checked above");

    use exr::prelude::*;
    let exr_size = Vec2(width as usize, height as usize);
    let mut layers = Vec::with_capacity(exr_slots.len());
    for slot in &exr_slots {
        let img = images
            .get(&slot.name)
            .expect("resolved presence checked above");
        let data = img.data.clone();
        let lw = img.width as usize;
        layers.push(Layer::new(
            exr_size,
            LayerAttributes::named(slot.name.as_str()),
            Encoding::FAST_LOSSLESS,
            SpecificChannels::rgba(move |pos: Vec2<usize>| {
                let i = (pos.1 * lw + pos.0) * 4;
                (data[i], data[i + 1], data[i + 2], data[i + 3])
            }),
        ));
    }
    let image = Image::from_layers(
        ImageAttributes::new(IntegerBounds::from_dimensions(exr_size)),
        layers,
    );
    ensure_parent_dir(node_id, exr_path)?;
    image.write().to_file(exr_path).map_err(|e| {
        format!("[CHECK] Compositor DAG node '{node_id}' EXR write to '{exr_path}' failed: {e}")
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "aetheria-cmp12b-{}-{tag}-{n}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn rgba_image(w: u32, h: u32, pixels: &[(f32, f32, f32, f32)]) -> FloatImage {
        let mut data = Vec::with_capacity(pixels.len() * 4);
        for &(r, g, b, a) in pixels {
            data.extend_from_slice(&[r, g, b, a]);
        }
        FloatImage::new(w, h, data).unwrap()
    }

    #[test]
    fn png_slot_writes_decodable_png() {
        let dir = temp_dir("png");
        let path = dir.join("beauty.png");
        let path_str = path.to_str().unwrap().to_string();
        let img = rgba_image(2, 1, &[(1.0, 0.0, 0.0, 1.0), (0.0, 1.0, 0.0, 1.0)]);
        let mut images = BTreeMap::new();
        images.insert("beauty".to_string(), img);
        let slots = vec![FileSlot {
            name: "beauty".to_string(),
            format: FileOutputFormat::Png,
            path: path_str.clone(),
        }];
        let result = write_file_outputs("out", &slots, None, &images);
        let decoded = image::open(&path).map(|d| {
            let rgba = d.to_rgba8();
            rgba.into_raw()
        });
        let _ = std::fs::remove_dir_all(&dir);
        result.expect("png write ok");
        let raw = decoded.expect("png decode ok");
        assert_eq!(raw, vec![255, 0, 0, 255, 0, 255, 0, 255]);
    }

    #[test]
    fn exr_slots_write_multilayer_exr() {
        use exr::prelude::*;
        let dir = temp_dir("exr");
        let path = dir.join("passes.exr");
        let path_str = path.to_str().unwrap().to_string();
        let beauty = rgba_image(
            2,
            1,
            &[(1.0, 0.5, 0.25, 1.0), (0.0, 0.75, 0.5, 1.0)],
        );
        let depth = rgba_image(2, 1, &[(0.25, 0.25, 0.25, 1.0), (0.75, 0.75, 0.75, 1.0)]);
        let mut images = BTreeMap::new();
        images.insert("beauty".to_string(), beauty);
        images.insert("depth".to_string(), depth);
        let slots = vec![
            FileSlot {
                name: "beauty".to_string(),
                format: FileOutputFormat::Exr,
                path: String::new(),
            },
            FileSlot {
                name: "depth".to_string(),
                format: FileOutputFormat::Exr,
                path: String::new(),
            },
        ];
        let result = write_file_outputs("out", &slots, Some(&path_str), &images);
        // Read everything back into memory before cleanup.
        let read_back = || -> std::result::Result<BTreeMap<String, BTreeMap<String, Vec<f32>>>, String> {
            let image = read()
                .no_deep_data()
                .largest_resolution_level()
                .all_channels()
                .all_layers()
                .all_attributes()
                .from_file(&path)
                .map_err(|e| format!("{e}"))?;
            let mut layers: BTreeMap<String, BTreeMap<String, Vec<f32>>> = BTreeMap::new();
            for layer in &image.layer_data {
                let layer_name = layer
                    .attributes
                    .layer_name
                    .as_ref()
                    .map_or_else(|| "main_layer".to_string(), Text::to_string);
                let mut channels: BTreeMap<String, Vec<f32>> = BTreeMap::new();
                for channel in &layer.channel_data.list {
                    channels.insert(
                        channel.name.to_string(),
                        channel.sample_data.values_as_f32().collect(),
                    );
                }
                layers.insert(layer_name, channels);
            }
            Ok(layers)
        };
        let layers = if result.is_ok() {
            read_back().ok()
        } else {
            None
        };
        let _ = std::fs::remove_dir_all(&dir);
        result.expect("exr write ok");
        let layers = layers.expect("exr read back ok");
        assert_eq!(layers.len(), 2, "two layers: {:?}", layers.keys().collect::<Vec<_>>());
        let beauty = &layers["beauty"];
        assert!((beauty["R"][0] - 1.0).abs() < 1e-6);
        assert!((beauty["G"][0] - 0.5).abs() < 1e-6);
        assert!((beauty["B"][1] - 0.5).abs() < 1e-6);
        assert!((beauty["A"][1] - 1.0).abs() < 1e-6);
        let depth = &layers["depth"];
        assert!((depth["R"][0] - 0.25).abs() < 1e-6);
        assert!((depth["R"][1] - 0.75).abs() < 1e-6);
    }

    #[test]
    fn exr_missing_path_and_dim_mismatch_are_checked() {
        let img = rgba_image(1, 1, &[(0.5, 0.5, 0.5, 1.0)]);
        let mut images = BTreeMap::new();
        images.insert("beauty".to_string(), img.clone());
        let slots = vec![FileSlot {
            name: "beauty".to_string(),
            format: FileOutputFormat::Exr,
            path: String::new(),
        }];
        let err = write_file_outputs("out", &slots, None, &images).unwrap_err();
        assert!(err.contains("exr_path"), "missing path err: {err}");

        images.insert("other".to_string(), rgba_image(2, 1, &[(0.0, 0.0, 0.0, 1.0); 2]));
        let slots = vec![
            FileSlot {
                name: "beauty".to_string(),
                format: FileOutputFormat::Exr,
                path: String::new(),
            },
            FileSlot {
                name: "other".to_string(),
                format: FileOutputFormat::Exr,
                path: String::new(),
            },
        ];
        let err = write_file_outputs("out", &slots, Some("unused.exr"), &images).unwrap_err();
        assert!(err.contains("dimensions"), "dim mismatch err: {err}");
    }

    /// End-to-end through the DAG evaluator: AOV -&gt; FileOutput(PNG slot).
    #[test]
    fn dag_file_output_node_writes_png_during_evaluation() {
        use crate::compositor::dag::{CompositorDag, DagLink, DagNode, DagNodeKind};
        use crate::compositor::AovChannel;
        let dir = temp_dir("dagpng");
        let path = dir.join("nested").join("out.png");
        let mut inputs = BTreeMap::new();
        inputs.insert(
            AovChannel::Combined,
            rgba_image(1, 1, &[(0.0, 0.0, 1.0, 1.0)]),
        );
        let dag = CompositorDag {
            nodes: vec![
                DagNode {
                    id: "src".into(),
                    kind: DagNodeKind::AovImageInput {
                        channel: AovChannel::Combined,
                    },
                },
                DagNode {
                    id: "fileout".into(),
                    kind: DagNodeKind::FileOutput {
                        slots: vec![FileSlot {
                            name: "beauty".to_string(),
                            format: FileOutputFormat::Png,
                            path: path.to_str().unwrap().to_string(),
                        }],
                        exr_path: None,
                    },
                },
            ],
            links: vec![DagLink {
                from_node: "src".into(),
                from_socket: "image".into(),
                to_node: "fileout".into(),
                to_socket: "beauty".into(),
            }],
        };
        let result = dag.evaluate(&inputs);
        let decoded = image::open(&path).ok().map(|d| d.to_rgba8().into_raw());
        let _ = std::fs::remove_dir_all(&dir);
        result.expect("dag evaluation with File Output ok");
        assert_eq!(decoded.expect("png written"), vec![0, 0, 255, 255]);
    }
}
