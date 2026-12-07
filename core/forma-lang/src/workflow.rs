//! Pure-Rust, WASM32-compatible engine workflows extracted from `forma-cli`, `forma-mcp`,
//! and `forma-server` (zero terminal UI, zero stdio MCP, zero TCP/HTTP server deps).
//!
//! Includes:
//! - RFC-4648 base64 codec (`base64_encode` / `base64_decode`)
//! - Fused `eval_with_critique` (`eval_script` + auto-lint critique)
//! - Unified `inspect_route` (`topic` | `lint` | `part` with `MeshFeatures` | overview + sync)
//! - Unified `tx_dispatch` (`checkpoint` | `rollback` | `undo` | `reset`)
//! - Multi-target `export_target_bytes` (PNG/SVG/GLB/OBJ/STL/STEP/3MF + freshness tracking)
//! - Stateless `process_mesh_bytes` (import -> scale -> `center_z0` -> decimate -> invariants/features -> export)
//! - `inspect_mesh_bytes` (`MeshInvariants` + `MeshFeatures::summary`)

use crate::{eval_script, spec_topic, Dialect};
use forma_core::export::export_mesh_bytes_with_unit;
use forma_core::features::{extract_features, MeshFeatures};
use forma_core::import::import_mesh_bytes_with_opts;
use forma_core::invariants::{LintOptions, MeshInvariants};
use forma_core::math::Vec3;
use forma_core::ops::decimate_mesh;
use forma_core::render::{
    render_blueprint_svg_string_with_unit, render_quad_png_bytes,
};
use forma_core::{Observation, Scene, Unit};

const B64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Pure-Rust RFC-4648 base64 encoder.
pub fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(((data.len() + 2) / 3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = chunk.get(1).copied().unwrap_or(0) as usize;
        let b2 = chunk.get(2).copied().unwrap_or(0) as usize;
        out.push(B64_TABLE[b0 >> 2] as char);
        out.push(B64_TABLE[((b0 & 0x03) << 4) | (b1 >> 4)] as char);
        if chunk.len() > 1 {
            out.push(B64_TABLE[((b1 & 0x0F) << 2) | (b2 >> 6)] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(B64_TABLE[b2 & 0x3F] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Pure-Rust RFC-4648 base64 decoder (ignores ASCII whitespace).
pub fn base64_decode(raw: &str) -> Result<Vec<u8>, String> {
    let mut cleaned: Vec<u8> = Vec::with_capacity(raw.len());
    for &b in raw.as_bytes() {
        if !b.is_ascii_whitespace() {
            cleaned.push(b);
        }
    }
    if cleaned.len() % 4 != 0 {
        return Err("invalid base64 length (must be a multiple of 4)".into());
    }
    let mut out = Vec::with_capacity((cleaned.len() / 4) * 3);
    for chunk in cleaned.chunks_exact(4) {
        let mut vals = [0u8; 4];
        let mut pad = 0usize;
        for (i, &c) in chunk.iter().enumerate() {
            if c == b'=' {
                pad += 1;
                vals[i] = 0;
            } else if pad > 0 {
                return Err("invalid base64 padding".into());
            } else {
                vals[i] = match c {
                    b'A'..=b'Z' => c - b'A',
                    b'a'..=b'z' => c - b'a' + 26,
                    b'0'..=b'9' => c - b'0' + 52,
                    b'+' => 62,
                    b'/' => 63,
                    _ => return Err(format!("invalid base64 character '{}'", c as char)),
                };
            }
        }
        if pad > 2 {
            return Err("invalid base64 padding count".into());
        }
        out.push((vals[0] << 2) | (vals[1] >> 4));
        if pad < 2 {
            out.push((vals[1] << 4) | (vals[2] >> 2));
        }
        if pad == 0 {
            out.push((vals[2] << 6) | vals[3]);
        }
    }
    Ok(out)
}

#[derive(Debug, Clone)]
pub struct EvalCritiqueResult {
    pub observation: Observation,
    pub critique_text: Option<String>,
    pub combined_text: String,
    pub revision: u64,
}

/// Fused transactional evaluation + automatic Layer-A critique (`forma-mcp` workflow).
pub fn eval_with_critique(
    scene: &mut Scene,
    dialect: Dialect,
    code: &str,
    strict: bool,
) -> Result<EvalCritiqueResult, String> {
    scene.strict_manifold = strict;
    let obs = eval_script(scene, dialect, code)?;
    let critique = scene.lint(LintOptions::default()).critique_text();
    let combined_text = match &critique {
        Some(c) => format!("{}\n{c}", obs.text),
        None => obs.text.clone(),
    };
    let revision = scene.revision();
    Ok(EvalCritiqueResult {
        observation: obs,
        critique_text: critique,
        combined_text,
        revision,
    })
}

#[derive(Debug, Clone)]
pub enum InspectQuery<'a> {
    Topic(&'a str),
    Lint,
    Part(&'a str),
    Overview,
}

/// Unified inspection router (`topic` | `lint` | `part` features | scene overview).
pub fn inspect_route(scene: &Scene, query: InspectQuery<'_>) -> Result<String, String> {
    match query {
        InspectQuery::Topic(topic) => spec_topic(topic).map(str::to_string),
        InspectQuery::Lint => Ok(scene.lint(LintOptions::default()).full_text()),
        InspectQuery::Part(part) => {
            let mut text = scene.observe_part(part).map_err(|e| e.to_string())?;
            if let Ok((name, feats)) = scene.features(Some(part)) {
                text.push('\n');
                text.push_str(&feats.summary(name, scene.unit));
            }
            Ok(text)
        }
        InspectQuery::Overview => {
            let mut text = scene.observe(0.0, None).text;
            if !text.contains("\nsync: ") {
                if let Some(sync) = scene.sync_status(false) {
                    text.push('\n');
                    text.push_str(&sync);
                }
            }
            Ok(text)
        }
    }
}

#[derive(Debug, Clone)]
pub enum TxAction<'a> {
    Checkpoint(&'a str),
    Rollback(&'a str),
    Undo,
    Reset,
}

/// Unified scene transaction dispatcher (`checkpoint` | `rollback` | `undo` | `reset`).
pub fn tx_dispatch(scene: &mut Scene, action: TxAction<'_>) -> Result<String, String> {
    match action {
        TxAction::Checkpoint(tag) => {
            scene.checkpoint(tag);
            Ok(format!(
                "OK checkpoint '{tag}' saved (parts={}, rev=r{})",
                scene.part_names().len(),
                scene.revision()
            ))
        }
        TxAction::Rollback(tag) => scene
            .rollback(tag)
            .map(|_| format!("OK rolled back to '{tag}'\n{}", scene.observe(0.0, None).text))
            .map_err(|e| e.to_string()),
        TxAction::Undo => scene
            .undo()
            .map(|_| format!("OK undo\n{}", scene.observe(0.0, None).text))
            .map_err(|e| e.to_string()),
        TxAction::Reset => {
            *scene = Scene::new();
            Ok("OK scene reset".into())
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ExportTarget<'a> {
    pub part: Option<&'a str>,
    pub is_scene: bool,
    pub format: &'a str,
    pub size: usize,
    pub view: &'a str,
}

/// Multi-target in-memory render/export dispatcher that keeps `mark_rendered`/`mark_exported` coherent.
pub fn export_target_bytes(
    scene: &mut Scene,
    target: ExportTarget<'_>,
) -> Result<(String, Vec<u8>, Option<String>), String> {
    let ext = target.format.trim().trim_start_matches('.').to_ascii_lowercase();
    let multi_note = if !target.is_scene && target.part.is_none() && scene.part_names().len() > 1 {
        let last = scene.last_part_name().unwrap_or("last");
        Some(format!(
            "NOTE: exported last part '{last}' only (parts={}); pass scene=true for all parts",
            scene.part_names().len()
        ))
    } else {
        None
    };

    if target.is_scene {
        if ext == "png" {
            let bytes = scene
                .render_preview_scene_view_bytes(target.size.max(64), target.view)
                .map_err(|e| e.to_string())?;
            scene.mark_rendered();
            return Ok((
                format!(
                    "OK rendered {}x{} scene {} preview (parts={})",
                    target.size.max(64),
                    target.size.max(64),
                    target.view,
                    scene.part_names().len()
                ),
                bytes,
                multi_note,
            ));
        }
        if ext == "svg" {
            let svg = scene
                .export_blueprint_svg_scene_string()
                .map_err(|e| e.to_string())?;
            scene.mark_exported();
            return Ok((
                format!(
                    "OK drew scene engineering blueprint (parts={})",
                    scene.part_names().len()
                ),
                svg.into_bytes(),
                multi_note,
            ));
        }
        let bytes = scene.export_scene_bytes(&ext).map_err(|e| e.to_string())?;
        scene.mark_exported();
        return Ok((
            format!(
                "OK exported multi-node scene .{ext} ({} bytes, parts={})",
                bytes.len(),
                scene.part_names().len()
            ),
            bytes,
            multi_note,
        ));
    }

    if ext == "png" {
        let bytes = scene
            .render_preview_view_bytes(target.part, target.size.max(64), target.view)
            .map_err(|e| e.to_string())?;
        scene.mark_rendered();
        return Ok((
            format!(
                "OK rendered {}x{} {} preview",
                target.size.max(64),
                target.size.max(64),
                target.view
            ),
            bytes,
            multi_note,
        ));
    }
    if ext == "svg" {
        let mesh = scene.merged_mesh(target.part).map_err(|e| e.to_string())?;
        let label = target
            .part
            .or_else(|| scene.last_part_name())
            .unwrap_or("PART");
        let svg = render_blueprint_svg_string_with_unit(&mesh, label, scene.unit)?;
        scene.mark_exported();
        return Ok((
            "OK drew engineering blueprint SVG".into(),
            svg.into_bytes(),
            multi_note,
        ));
    }

    let mesh = scene.merged_mesh(target.part).map_err(|e| e.to_string())?;
    let inv = MeshInvariants::compute(&mesh);
    let bytes = if ext == "glb" {
        scene
            .export_part_glb_bytes(target.part)
            .map_err(|e| e.to_string())?
    } else {
        scene.export_mesh_bytes(&mesh, &ext)?
    };
    scene.mark_exported();
    Ok((
        format!(
            "OK exported .{ext} V={} F={} WT={} NM={} vol={:.3}",
            inv.verts,
            inv.faces,
            if inv.watertight { "ok" } else { "BAD" },
            inv.non_manifold_edges,
            inv.volume
        ),
        bytes,
        multi_note,
    ))
}

#[derive(Debug, Clone)]
pub struct MeshProcessRequest<'a> {
    pub bytes: &'a [u8],
    pub input_format: &'a str,
    pub output_format: &'a str,
    pub yup: Option<bool>,
    pub scale: Option<[f64; 3]>,
    pub center_z0: bool,
    pub decimate_ratio: Option<f64>,
    pub target_faces: Option<usize>,
    pub preview_size: usize,
    pub output_unit: Unit,
}

#[derive(Debug, Clone)]
pub struct MeshProcessResult {
    pub bytes: Vec<u8>,
    pub invariants: MeshInvariants,
    pub features: MeshFeatures,
}

/// Stateless mesh ingest -> transform/ground -> decimate -> analyze -> export pipeline (`forma-server::handle_process`).
pub fn process_mesh_bytes(req: MeshProcessRequest<'_>) -> Result<MeshProcessResult, String> {
    let mut mesh = import_mesh_bytes_with_opts(req.bytes, req.input_format, req.yup)?;
    // glTF positions are always in metres (and `.glb` export converts back to metres), so normalize
    // `.glb` inputs into `req.output_unit` like `forma-server::handle_process`.
    let k = req.output_unit.meters_per_unit();
    if req.input_format.trim().trim_start_matches('.').eq_ignore_ascii_case("glb") && k != 1.0 {
        mesh.scale(Vec3::new(1.0 / k, 1.0 / k, 1.0 / k));
    }
    if let Some([sx, sy, sz]) = req.scale {
        if !sx.is_finite()
            || !sy.is_finite()
            || !sz.is_finite()
            || sx.abs() <= 1e-6
            || sy.abs() <= 1e-6
            || sz.abs() <= 1e-6
        {
            return Err("scale values must be finite and non-zero".into());
        }
        mesh.scale(Vec3::new(sx, sy, sz));
    }
    if req.center_z0 {
        let bb = mesh.aabb();
        if bb.is_valid() {
            let c = bb.center();
            mesh.translate(Vec3::new(-c.x, -c.y, -bb.min.z));
        }
    }
    if req.decimate_ratio.is_some() || req.target_faces.is_some() {
        let ratio = req.decimate_ratio.unwrap_or(1.0);
        mesh = decimate_mesh(&mesh, ratio, req.target_faces, 1)?;
    }

    let invariants = MeshInvariants::compute(&mesh);
    let features = extract_features(&mesh);
    let out_fmt = req
        .output_format
        .trim()
        .trim_start_matches('.')
        .to_ascii_lowercase();
    let bytes = match out_fmt.as_str() {
        "png" => render_quad_png_bytes(&mesh, req.preview_size.max(64))?,
        "svg" => render_blueprint_svg_string_with_unit(&mesh, "PROCESSED ITEM", req.output_unit)?
            .into_bytes(),
        other => export_mesh_bytes_with_unit(&mesh, other, req.output_unit)?,
    };

    Ok(MeshProcessResult {
        bytes,
        invariants,
        features,
    })
}

#[derive(Debug, Clone)]
pub struct MeshInspectSummary {
    pub invariants: MeshInvariants,
    pub features: MeshFeatures,
    pub summary_text: String,
}

/// Imports external mesh bytes and extracts full geometric invariants + semantic features (`forma-cli::inspect`).
pub fn inspect_mesh_bytes(
    bytes: &[u8],
    input_format: &str,
    yup: Option<bool>,
    name: &str,
    unit: Unit,
) -> Result<MeshInspectSummary, String> {
    let mut mesh = import_mesh_bytes_with_opts(bytes, input_format, yup)?;
    let k = unit.meters_per_unit();
    if input_format.trim().trim_start_matches('.').eq_ignore_ascii_case("glb") && k != 1.0 {
        mesh.scale(Vec3::new(1.0 / k, 1.0 / k, 1.0 / k));
    }
    let invariants = MeshInvariants::compute(&mesh);
    let features = extract_features(&mesh);
    let summary_text = format!(
        "V={} F={} WT={} NM={} vol={:.4}\n{}",
        invariants.verts,
        invariants.faces,
        if invariants.watertight { "ok" } else { "BAD" },
        invariants.non_manifold_edges,
        invariants.volume,
        features.summary(name, unit)
    );
    Ok(MeshInspectSummary {
        invariants,
        features,
        summary_text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workflow_base64_eval_inspect_tx_export_and_process_work_end_to_end() {
        let payload = b"Forma + Aetheria WASM workflow!";
        let enc = base64_encode(payload);
        assert_eq!(base64_decode(&enc).unwrap(), payload);

        let mut scene = Scene::new();
        let ev = eval_with_critique(
            &mut scene,
            Dialect::Pipe,
            "plate = box(2, 1, 0.2) | sub(cyl(0.25, 0.4), at=(0, 0, -0.1))",
            true,
        )
        .expect("eval_with_critique");
        assert!(ev.observation.ok);

        assert!(tx_dispatch(&mut scene, TxAction::Checkpoint("before_bevel"))
            .unwrap()
            .contains("saved"));
        let part_info = inspect_route(&scene, InspectQuery::Part("plate")).unwrap();
        assert!(part_info.contains("plate"));
        assert!(inspect_route(&scene, InspectQuery::Lint).is_ok());

        let (msg, glb, _) = export_target_bytes(
            &mut scene,
            ExportTarget {
                part: Some("plate"),
                is_scene: false,
                format: "glb",
                size: 256,
                view: "quad",
            },
        )
        .expect("export glb");
        assert!(msg.contains("WT=ok") && glb.starts_with(b"glTF"));

        let inspected = inspect_mesh_bytes(&glb, "glb", None, "plate", Unit::Millimeter)
            .expect("inspect_mesh_bytes");
        assert!(inspected.invariants.watertight);
        assert!(!inspected.features.cylinders.is_empty());

        let processed = process_mesh_bytes(MeshProcessRequest {
            bytes: &glb,
            input_format: "glb",
            output_format: "step",
            yup: None,
            scale: Some([2.0, 2.0, 1.0]),
            center_z0: true,
            decimate_ratio: None,
            target_faces: None,
            preview_size: 256,
            output_unit: Unit::Millimeter,
        })
        .expect("process_mesh_bytes");
        assert!(processed.invariants.watertight);
        let step = String::from_utf8(processed.bytes).unwrap();
        assert!(step.contains("ISO-10303-21"));
    }
}
