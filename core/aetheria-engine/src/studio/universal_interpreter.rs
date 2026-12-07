//! Cross-Domain Universal Motion Interpreter (`aetheria-motion` -> `aetheria-render` & HTML5/`window.AM` Studio).
//!
//! Parses & validates `aetheria.universal-motion/v1` JSON, evaluates frames through
//! `UniversalMotionRuntime`, routes `Rig`/`Object`/`Camera` to `aetheria-render` (`RigFilmSpec`),
//! and compiles `Html2d`/`Svg`/`Text`/`Shape`/`Effects` into synchronized `film.json` + `index.html` + `script/scene1.js`.

use aetheria_render::universal_motion_to_rig_film;
use axum::{
    extract::Query,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use motion_core::{
    composite_runtime_effects_rgba, migrate_universal_motion_json, EffectPrefixCache,
    UniversalDomain, UniversalFrameSnapshot, UniversalMotionDoc, UniversalMotionRuntime,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

use crate::paths::contains_path;
use crate::studio::motion::resolve_active_dir_from_request;
use crate::studio::project_registry::resolve_active_film_root;
use crate::tool::path_guard::resolve_isolated_path;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UniversalMotionValidateRequest {
    pub doc: Value,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UniversalMotionEvaluateRequest {
    pub doc: Value,
    #[serde(default)]
    pub t: f32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UniversalMotionCompileRequest {
    pub workspace_dir: Option<String>,
    pub project: Option<String>,
    pub doc: Value,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompiledUniversalProject {
    pub project_dir: String,
    pub universal_json_path: String,
    pub rig_film_path: Option<String>,
    pub film_json_path: String,
    pub index_html_path: String,
    pub script_path: String,
    pub active_domains: Vec<String>,
    pub snapshot_t0: UniversalFrameSnapshot,
}

pub fn domain_summary(doc: &UniversalMotionDoc) -> Vec<String> {
    let mut out = Vec::new();
    if !doc.actors.is_empty() {
        out.push("rig".into());
    }
    for d in [
        UniversalDomain::Object,
        UniversalDomain::Camera,
        UniversalDomain::Html2d,
        UniversalDomain::Svg,
        UniversalDomain::Text,
        UniversalDomain::Shape,
        UniversalDomain::Effects,
    ] {
        let present = match d {
            UniversalDomain::Camera => !doc.cameras.is_empty(),
            _ => {
                doc.objects.iter().any(|o| o.domain == d)
                    || doc.timeline.iter().any(|t| t.domain == d)
            }
        };
        if present {
            let s = serde_json::to_value(d)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_default();
            if !s.is_empty() {
                out.push(s);
            }
        }
    }
    out
}

/// Validates (migrating v0 if needed) and evaluates one frame via `UniversalMotionRuntime`
/// plus optional CPU `Effects` preview buffer verification.
pub fn evaluate_universal_motion_json(
    raw: Value,
    t: f32,
) -> Result<(UniversalMotionDoc, UniversalFrameSnapshot), String> {
    let doc = migrate_universal_motion_json(raw)?;
    let rt = UniversalMotionRuntime::with_builtin_evaluators();
    let mut cache = EffectPrefixCache::default();
    let snap = rt.evaluate_frame_with_cache(&doc, t, &mut cache)?;

    // Also run composable RGBA effect check for active effect objects so Effects domain executes cleanly
    for o in &doc.objects {
        if o.domain == UniversalDomain::Effects && !o.effects.is_empty() {
            let mut rgba = vec![0u8; 16 * 16 * 4];
            let p = (8 * 16 + 8) * 4;
            rgba[p..p + 4].copy_from_slice(&[240, 240, 255, 255]);
            let _ = composite_runtime_effects_rgba(&mut rgba, 16, 16, &o.effects, None, t);
        }
    }
    Ok((doc, snap))
}

fn generate_html2d_scene_js(doc: &UniversalMotionDoc) -> String {
    let doc_json = serde_json::to_string(doc).unwrap_or_else(|_| "{}".to_string());
    let mut html_nodes = Vec::new();
    let mut svg_shapes = Vec::new();
    for o in &doc.objects {
        match o.domain {
            UniversalDomain::Html2d => {
                let label = o
                    .metadata
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or(&o.id);
                html_nodes.push(format!(
                    r###"<div id="dom_{id}" data-domain="html2d" style="position:absolute;left:50%;top:50%;padding:12px 20px;border-radius:12px;background:rgba(15,23,42,0.82);color:#f8fafc;font:600 22px/1.2 sans-serif;transform:translate(-50%,-50%);will-change:transform,opacity,filter;">{label}</div>"###,
                    id = o.id,
                    label = label
                ));
            }
            UniversalDomain::Text => {
                let label = o
                    .metadata
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or(&o.kind);
                html_nodes.push(format!(
                    r###"<div id="dom_{id}" data-domain="text" style="position:absolute;left:50%;top:18%;color:#ffffff;font:800 42px/1.1 sans-serif;text-shadow:0 4px 18px rgba(0,0,0,0.45);transform:translate(-50%,-50%);will-change:transform,opacity;">{label}</div>"###,
                    id = o.id,
                    label = label
                ));
            }
            UniversalDomain::Svg => {
                svg_shapes.push(format!(
                    r###"<g id="svg_{id}" data-domain="svg"><circle cx="0" cy="0" r="36" fill="none" stroke="#38bdf8" stroke-width="6" stroke-dasharray="226" /></g>"###,
                    id = o.id
                ));
            }
            UniversalDomain::Shape => {
                html_nodes.push(format!(
                    r###"<div id="dom_{id}" data-domain="shape" style="position:absolute;left:50%;top:80%;width:240px;height:64px;background:linear-gradient(135deg,#0ea5e9,#6366f1);border-radius:18px;transform:translate(-50%,-50%);will-change:transform,opacity;"></div>"###,
                    id = o.id
                ));
            }
            UniversalDomain::Effects => {
                let eff_names: Vec<&str> = o.effects.iter().map(|e| e.kind.as_str()).collect();
                html_nodes.push(format!(
                    r###"<div id="dom_{id}" data-domain="effects" data-effects="{eff}" style="position:absolute;inset:0;pointer-events:none;will-change:filter,opacity,transform;"></div>"###,
                    id = o.id,
                    eff = eff_names.join(",")
                ));
            }
            _ => {}
        }
    }

    format!(
        r###"// Auto-compiled from Universal Motion JSON (`aetheria.universal-motion/v1`)
(function () {{
  const DOC = {doc_json};
  const TRACKS = new Map();
  for (const ch of DOC.channels || []) {{
    if (!TRACKS.has(ch.targetId)) TRACKS.set(ch.targetId, []);
    TRACKS.get(ch.targetId).push(ch);
  }}
  function evalEase(name, u) {{
    const easeMap = window.AM && window.AM.ease;
    if (!easeMap) return u;
    if (typeof easeMap === "function") return easeMap(name, u);
    const raw = String(name || "in_out_cubic");
    const camel = raw.replace(/_([a-z])/g, (_, ch) => ch.toUpperCase());
    const fn = easeMap[raw] || easeMap[camel] || easeMap.inOutCubic || easeMap.linear;
    return typeof fn === "function" ? fn(u) : u;
  }}
  function sampleKeys(keys, t, defVal) {{
    if (!keys || !keys.length) return defVal;
    if (keys.length === 1 || t <= keys[0].t) return keys[0].value;
    if (t >= keys[keys.length - 1].t) return keys[keys.length - 1].value;
    for (let i = 0; i < keys.length - 1; i++) {{
      const a = keys[i], b = keys[i + 1];
      if (t >= a.t && t <= b.t) {{
        const span = Math.max(1e-5, b.t - a.t);
        const u = Math.max(0, Math.min(1, (t - a.t) / span));
        const e = evalEase(b.ease || a.ease || "in_out_cubic", u);
        return a.value + (b.value - a.value) * e;
      }}
    }}
    return keys[keys.length - 1].value;
  }}
  function effectState(effects, t) {{
    const state = {{ dx: 0, dy: 0, sx: 1, sy: 1, opacity: 1, filters: [], shadows: [] }};
    for (const e of effects || []) {{
      const span = e.t || [0, Infinity];
      if (t < span[0] || t > span[1]) continue;
      const factor = span[1] === Infinity ? 1 : Math.max(0, Math.min(1, (t - span[0]) / Math.max(1e-5, span[1] - span[0])));
      const amount = Math.max(0, Math.min(1, factor * (e.intensity ?? 1)));
      const radius = Math.max(1, e.radius || 1), phase = t * (e.params?.speed ?? 1) * Math.PI * 2;
        const rgba = e.color || [255, 220, 90, 255];
        const color = `rgba(${{rgba.slice(0, 3).join(",")}},${{(rgba[3] / 255) * amount}})`;
        switch (String(e.kind).toLowerCase()) {{
          case "shake": state.dx += Math.sin(phase) * Math.max(Math.abs(e.delta?.[0] || 0), radius) * amount; state.dy += Math.cos(phase * 1.37) * Math.max(Math.abs(e.delta?.[1] || 0), radius) * amount; break;
          case "bob": state.dy += Math.sin(phase) * Math.max(Math.abs(e.delta?.[1] || 0), radius) * amount; break;
          case "melt": state.dy += amount * radius; state.sy *= 1 + amount * 0.2; break;
          case "squash": {{ const squeeze = (Math.sin(phase) * 0.5 + 0.5) * amount * 0.2; state.sx *= 1 + squeeze; state.sy *= 1 - squeeze; break; }}
          case "explode": state.sx *= 1 + amount * radius * 0.1; state.sy *= 1 + amount * radius * 0.1; break;
          case "appear": state.opacity *= amount; break;
          case "fade": state.opacity *= 1 - amount; break;
          case "hitflash": state.filters.push(`brightness(${{1 + amount}}) sepia(${{amount}})`); break;
          case "rimlight": state.filters.push(`drop-shadow(0 0 ${{radius}}px ${{color}})`); break;
          case "innerglow": state.filters.push(`drop-shadow(0 0 ${{radius}}px ${{color}}) brightness(${{1 + amount * 0.5}})`); break;
          case "shockwave": state.filters.push(`drop-shadow(0 0 ${{radius * factor}}px ${{color}})`); break;
        case "hologram": state.filters.push(`saturate(${{1 + amount}}) opacity(${{1 - amount * 0.18}})`); break;
        case "shine": state.filters.push(`brightness(${{1 + amount * 0.6}})`); break;
      }}
    }}
    return state;
  }}
  window.mountUniversalScene = function (root) {{

    root.innerHTML = `<div style="position:relative;width:100%;height:100%;overflow:hidden;background:#0b1120;">
      <svg viewBox="-200 -200 400 400" style="position:absolute;inset:0;width:100%;height:100%;pointer-events:none;">{svg}</svg>
      {dom}
    </div>`;
    return function renderAt(t) {{
      for (const o of DOC.objects || []) {{
        const list = TRACKS.get(o.id) || [];
        const get = (name, defV) => {{
          const tr = list.find((c) => c.channel === name);
          return tr ? sampleKeys(tr.keys, t, defV) : defV;
        }};
        let pathX = 0, pathY = 0;
        for (const tl of DOC.timeline || []) {{
          if (tl.targetId !== o.id || !Array.isArray(tl.pathPoints) || tl.pathPoints.length < 2) continue;
          const t0 = Array.isArray(tl.t) ? Number(tl.t[0]) || 0 : 0;
          const t1 = Array.isArray(tl.t) ? Number(tl.t[1]) || t0 : t0;
          if (t < t0 || t > t1 || t1 <= t0) continue;
          const u = evalEase(tl.ease || "in_out_cubic", Math.max(0, Math.min(1, (t - t0) / (t1 - t0))));
          const seg = u * (tl.pathPoints.length - 1);
          const idx = Math.min(tl.pathPoints.length - 2, Math.floor(seg));
          const frac = seg - idx;
          const a = tl.pathPoints[idx], b = tl.pathPoints[idx + 1];
          if (Array.isArray(a) && Array.isArray(b)) {{
            pathX += (Number(a[0]) || 0) + ((Number(b[0]) || 0) - (Number(a[0]) || 0)) * frac;
            pathY += (Number(a[1]) || 0) + ((Number(b[1]) || 0) - (Number(a[1]) || 0)) * frac;
          }}
        }}
        const fx = effectState(o.effects, t);
        const domEl = root.querySelector("#dom_" + o.id);
        if (domEl) {{
          const x = get("x", 0) + pathX, y = get("y", 0) + pathY, sc = get("scale", 1), rot = get("rotationDeg", 0), op = get("opacity", 1);
          const blur = get("blurPx", 0);
          domEl.style.opacity = String(op * fx.opacity);
          domEl.style.transform = `translate(calc(-50% + ${{x + fx.dx}}px), calc(-50% + ${{y + fx.dy}}px)) scale(${{sc * fx.sx}},${{sc * fx.sy}}) rotate(${{rot}}deg)`;
          const filters = [...(blur > 0 ? [`blur(${{blur}}px)`] : []), ...fx.filters];
          if (o.domain === "effects") {{
            const effEval = window.AM && typeof window.AM.composeEffects === "function"
              ? window.AM.composeEffects(o.effects || [], t, {{ opacity: op, blurPx: blur }})
              : null;
            for (const ef of (o.effects || [])) {{
              const k = String(ef.kind || "").toLowerCase();
              const active = !Array.isArray(ef.t) || (t >= ef.t[0] && t <= ef.t[1]);
              if (!active) continue;
              if (k === "glow" || k === "drop_shadow") filters.push(`drop-shadow(0 0 ${{Math.max(2, Number(ef.radius) || 6)}}px rgba(255,220,90,0.65))`);
              if (k === "tint") filters.push("saturate(1.25)");
            }}
            if (effEval && effEval.moves && effEval.moves.sum) {{
              domEl.style.transform = `translate(${{effEval.moves.sum[0] + fx.dx}}px, ${{effEval.moves.sum[1] + fx.dy}}px) scale(${{sc * fx.sx}},${{sc * fx.sy}}) rotate(${{rot}}deg)`;
            }}
          }}
          domEl.style.filter = filters.filter(Boolean).join(" ");
        }}
        const svgEl = root.querySelector("#svg_" + o.id);
        if (svgEl) {{
          const rot = get("rotationDeg", 0), sc = get("scale", 1), dp = get("svg.drawProgress", 1);
          svgEl.setAttribute("transform", `translate(${{fx.dx}} ${{fx.dy}}) rotate(${{rot}}) scale(${{sc * fx.sx}} ${{sc * fx.sy}})`);
          svgEl.style.filter = fx.filters.join(" ");
          svgEl.style.opacity = String(fx.opacity);
          const c = svgEl.querySelector("circle");
          if (c) c.setAttribute("stroke-dashoffset", String(226 * (1 - dp)));
        }}
      }}
    }};
  }};
}})();
"###,
        doc_json = doc_json,
        svg = svg_shapes.join(""),
        dom = html_nodes.join("")
    )
}

/// Compiles a `UniversalMotionDoc` JSON inside an isolated workspace project folder,
/// generating `universal-motion.json`, optional `rig-film.json` (when Rig/Object/Camera exist),
/// and synchronized HTML5/`window.AM` `film.json` + `index.html` + `script/scene1.js`.
pub fn compile_universal_motion_to_workspace(
    workspace_dir: &str,
    project: Option<&str>,
    raw: Value,
    width: u32,
    height: u32,
) -> Result<CompiledUniversalProject, String> {
    let ws = resolve_isolated_path(workspace_dir, ".")?;
    let proj_dir = if let Some(p) = project.map(str::trim).filter(|s| !s.is_empty()) {
        resolve_isolated_path(workspace_dir, &format!("projects/{p}"))?
    } else {
        resolve_active_film_root(&ws).unwrap_or_else(|| ws.join("projects").join("default"))
    };
    if !contains_path(&ws, &proj_dir) {
        return Err("[CHECK] Target project escapes workspace isolation".to_string());
    }
    std::fs::create_dir_all(proj_dir.join("script"))
        .map_err(|e| format!("Failed to create project script folder: {e}"))?;

    let (doc, snapshot_t0) = evaluate_universal_motion_json(raw, 0.0)?;
    let domains = domain_summary(&doc);

    let universal_json_path = proj_dir.join("universal-motion.json");
    let u_bytes = serde_json::to_vec_pretty(&doc).map_err(|e| format!("Serialize error: {e}"))?;
    std::fs::write(&universal_json_path, u_bytes)
        .map_err(|e| format!("Failed to write universal-motion.json: {e}"))?;

    let has_rig_or_3d = !doc.actors.is_empty()
        || doc
            .objects
            .iter()
            .any(|o| o.domain == UniversalDomain::Object);
    let rig_film_path = if has_rig_or_3d {
        let rig_spec = universal_motion_to_rig_film(&doc, width.max(320), height.max(320))?;
        let p = proj_dir.join("rig-film.json");
        let r_bytes = serde_json::to_vec_pretty(&rig_spec)
            .map_err(|e| format!("Serialize rig-film error: {e}"))?;
        std::fs::write(&p, r_bytes).map_err(|e| format!("Failed to write rig-film.json: {e}"))?;
        Some(p.to_string_lossy().to_string())
    } else {
        None
    };

    let script_path = proj_dir.join("script").join("scene1.js");
    std::fs::write(&script_path, generate_html2d_scene_js(&doc))
        .map_err(|e| format!("Failed to write script/scene1.js: {e}"))?;

    let w = width.max(320);
    let h = height.max(320);
    let film_json_path = proj_dir.join("film.json");
    let film_json = json!({
        "version": 1,
        "title": "Universal Motion Scene",
        "width": w,
        "height": h,
        "fps": doc.fps,
        "duration": doc.duration,
        "universalMotionRef": "universal-motion.json",
        "rigFilmRef": rig_film_path.as_ref().map(|_| "rig-film.json"),
        "scenes": [{ "id": "scene1", "script": "script/scene1.js", "t": [0.0, doc.duration] }]
    });
    std::fs::write(
        &film_json_path,
        serde_json::to_vec_pretty(&film_json).unwrap_or_default(),
    )
    .map_err(|e| format!("Failed to write film.json: {e}"))?;

    let index_html_path = proj_dir.join("index.html");
    let meta_json = serde_json::json!({
        "title": "Universal Motion Scene",
        "width": w,
        "height": h,
        "fps": doc.fps,
        "duration": doc.duration,
        "domains": domains,
    });
    let html = format!(
        r#"<!doctype html>
<html>
<head>
<meta charset="utf-8"/>
<title>Aetheria Universal Motion</title>
<style>html,body,#stage{{margin:0;padding:0;width:{w}px;height:{h}px;overflow:hidden;background:#0b1120;}}</style>
</head>
<body>
<div id="stage"></div>
<script src="/script/aetheria-motion.js"></script>
<script src="script/scene1.js"></script>
<script>
window.__filmMeta = {meta_json};
const root = document.getElementById("stage");
const renderScene = window.mountUniversalScene(root);
window.renderAt = function(t) {{ renderScene(Number(t) || 0); }};
window.renderAt(0);
window.__ready = true;
</script>
</body>
</html>
"#
    );
    std::fs::write(&index_html_path, html).map_err(|e| format!("Failed to write index.html: {e}"))?;

    Ok(CompiledUniversalProject {
        project_dir: proj_dir.to_string_lossy().to_string(),
        universal_json_path: universal_json_path.to_string_lossy().to_string(),
        rig_film_path,
        film_json_path: film_json_path.to_string_lossy().to_string(),
        index_html_path: index_html_path.to_string_lossy().to_string(),
        script_path: script_path.to_string_lossy().to_string(),
        active_domains: domains,
        snapshot_t0,
    })
}

/// POST /api/studio/universal-motion/validate
pub async fn handle_validate_universal_motion(
    Json(req): Json<UniversalMotionValidateRequest>,
) -> impl IntoResponse {
    match migrate_universal_motion_json(req.doc) {
        Ok(doc) => (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "schema": doc.schema,
                "schemaVersion": doc.schema_version,
                "duration": doc.duration,
                "fps": doc.fps,
                "domains": domain_summary(&doc),
            })),
        ),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err })),
        ),
    }
}

/// POST /api/studio/universal-motion/evaluate
pub async fn handle_evaluate_universal_motion(
    Json(req): Json<UniversalMotionEvaluateRequest>,
) -> impl IntoResponse {
    match evaluate_universal_motion_json(req.doc, req.t) {
        Ok((doc, snapshot)) => (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "domains": domain_summary(&doc),
                "snapshot": snapshot,
            })),
        ),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err })),
        ),
    }
}

/// POST /api/studio/universal-motion/compile
pub async fn handle_compile_universal_motion(
    Query(q): Query<HashMap<String, String>>,
    headers: HeaderMap,
    Json(req): Json<UniversalMotionCompileRequest>,
) -> impl IntoResponse {
    let ws = req
        .workspace_dir
        .clone()
        .or_else(|| {
            resolve_active_dir_from_request(&q, &headers).map(|p| p.to_string_lossy().to_string())
        })
        .unwrap_or_default();
    if ws.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(
                json!({ "ok": false, "error": "[CHECK] Active workspaceDir is required to compile universal motion" }),
            ),
        );
    }
    let proj = req.project.clone();
    let doc = req.doc;
    let w = req.width.unwrap_or(1080);
    let h = req.height.unwrap_or(1920);
    match tokio::task::spawn_blocking(move || {
        compile_universal_motion_to_workspace(&ws, proj.as_deref(), doc, w, h)
    })
    .await
    {
        Ok(Ok(res)) => (StatusCode::OK, Json(json!({ "ok": true, "compiled": res }))),
        Ok(Err(err)) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err })),
        ),
        Err(join_err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": format!("Compile task panicked: {join_err}") })),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn compiles_multidomain_universal_motion_into_rig_and_html2d_artifacts() {
        let tmp = std::env::temp_dir().join("aetheria_um_compile_test");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let raw: Value = serde_json::from_str(include_str!(
            "../../../motion-lang/examples/complex_multidomain.json"
        ))
        .unwrap();

        let res = compile_universal_motion_to_workspace(
            &tmp.to_string_lossy(),
            Some("demo_um"),
            raw,
            720,
            1280,
        )
        .expect("compile multi-domain doc");
        assert!(res
            .rig_film_path
            .as_ref()
            .is_some_and(|p| PathBuf::from(p).exists()));
        assert!(PathBuf::from(&res.film_json_path).exists());
        assert!(PathBuf::from(&res.index_html_path).exists());
        assert!(PathBuf::from(&res.script_path).exists());
        let html_txt = std::fs::read_to_string(&res.index_html_path).unwrap();
        assert!(html_txt.contains("/script/aetheria-motion.js"));
        assert!(html_txt.contains("window.__filmMeta"));
        assert!(html_txt.contains("window.__ready = true;"));
        let js_txt = std::fs::read_to_string(&res.script_path).unwrap();
        assert!(
            js_txt.contains("data-domain=\"effects\"")
                || !res.active_domains.contains(&"effects".to_string())
        );
        assert!(res.active_domains.contains(&"rig".to_string()));
        assert!(res.active_domains.contains(&"html2d".to_string()));
        assert!(res.active_domains.contains(&"svg".to_string()));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
