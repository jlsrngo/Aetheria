//! Prompt Directive Resolvers:
//! - Active video reference report injection (`ref_report.md`)
//! - Explicit `@filename` workspace file mentions
//! - Motion style / skill slash commands (`/<style>`)
//! - Audio / voice preset slash commands (`/audio:<style>`, `/voice:<style>`)

use std::path::Path;

const STYLE_JSON_SOFT_CAP_CHARS: usize = 6_000;

fn compact_scene_entry(sc: &serde_json::Value, max_regions: usize) -> serde_json::Value {
    let Some(obj) = sc.as_object() else {
        return sc.clone();
    };
    let mut out = serde_json::Map::new();
    for key in [
        "index",
        "id",
        "role",
        "start",
        "end",
        "duration",
        "durationFrames",
        "keyframe",
        "keyframes",
        "motion",
        "motionEnergy",
        "cleanPlate",
    ] {
        if let Some(v) = obj.get(key) {
            out.insert(key.to_string(), v.clone());
        }
    }
    if let Some(layout) = obj.get("layout").and_then(serde_json::Value::as_object) {
        let mut ly_out = serde_json::Map::new();
        for key in [
            "visual_archetype",
            "visualArchetype",
            "is_dark_scene",
            "card_count",
            "pill_count",
            "scatter_count",
            "top",
            "hero",
            "bottom",
        ] {
            if let Some(v) = layout.get(key) {
                ly_out.insert(key.to_string(), v.clone());
            }
        }
        if let Some(pal) = layout.get("palette").and_then(serde_json::Value::as_object) {
            let mut pal_out = serde_json::Map::new();
            for key in [
                "bgHex",
                "surfaceHex",
                "textHex",
                "accentHex",
                "secondaryAccentHex",
                "isDark",
            ] {
                if let Some(v) = pal.get(key) {
                    pal_out.insert(key.to_string(), v.clone());
                }
            }
            ly_out.insert("palette".to_string(), serde_json::Value::Object(pal_out));
        }
        if max_regions > 0 {
            if let Some(regs) = layout.get("regions").and_then(serde_json::Value::as_array) {
                let mut prioritized: Vec<&serde_json::Value> = regs
                    .iter()
                    .filter(|r| r.get("kind").and_then(serde_json::Value::as_str) == Some("text"))
                    .collect();
                for r in regs {
                    if r.get("kind").and_then(serde_json::Value::as_str) != Some("text") {
                        prioritized.push(r);
                    }
                }
                let compact_regs: Vec<serde_json::Value> = prioritized
                    .into_iter()
                    .take(max_regions)
                    .map(|r| {
                        let Some(ro) = r.as_object() else {
                            return r.clone();
                        };
                        let mut ro_out = serde_json::Map::new();
                        for key in [
                            "kind", "zone", "text", "x", "y", "w", "h", "fillHex", "motion",
                        ] {
                            if let Some(v) = ro.get(key) {
                                ro_out.insert(key.to_string(), v.clone());
                            }
                        }
                        serde_json::Value::Object(ro_out)
                    })
                    .collect();
                ly_out.insert(
                    "regions".to_string(),
                    serde_json::Value::Array(compact_regs),
                );
            }
        }
        out.insert("layout".to_string(), serde_json::Value::Object(ly_out));
    }
    serde_json::Value::Object(out)
}

/// Summarizes `style.json` cleanly while keeping ALL scenes intact (no raw mid-JSON truncation).
pub(crate) fn summarize_style_json_compact(raw: &str, max_chars: usize) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let Ok(parsed) = serde_json::from_str::<serde_json::Value>(trimmed) else {
        return trimmed.chars().take(max_chars).collect();
    };
    let Some(obj) = parsed.as_object() else {
        return trimmed.chars().take(max_chars).collect();
    };

    for region_limit in [6usize, 3, 0] {
        let mut compact = serde_json::Map::new();
        for key in [
            "sourceVideo",
            "totalDuration",
            "fps",
            "width",
            "height",
            "aspectRatio",
            "fidelityTarget",
            "passThreshold",
            "ocrAvailable",
            "ocrWarning",
            "extractorBackend",
            "pythonCvUnavailable",
            "palette",
            "safeZone",
            "typography",
            "cutTimestamps",
        ] {
            if let Some(v) = obj.get(key) {
                compact.insert(key.to_string(), v.clone());
            }
        }
        if let Some(scenes) = obj.get("scenes").and_then(serde_json::Value::as_array) {
            let compact_scenes: Vec<serde_json::Value> = scenes
                .iter()
                .map(|s| compact_scene_entry(s, region_limit))
                .collect();
            compact.insert(
                "scenes".to_string(),
                serde_json::Value::Array(compact_scenes),
            );
        }
        compact.insert("compactedForContext".to_string(), serde_json::json!(true));
        if let Ok(serialized) = serde_json::to_string_pretty(&serde_json::Value::Object(compact)) {
            if serialized.chars().count() <= max_chars || region_limit == 0 {
                return serialized;
            }
        }
    }

    trimmed.chars().take(max_chars).collect()
}

/// Injects active video reference report (and keyframe inventory) if present in workspace.
pub fn resolve_reference_report(workspace_dir: &str) -> Option<String> {
    resolve_reference_report_for_prompt(workspace_dir, "")
}

/// Injects active video reference context adapted cleanly for read-only planning questions vs build turns.
pub fn resolve_reference_report_for_prompt(
    workspace_dir: &str,
    prompt_text: &str,
) -> Option<String> {
    let ws_path = Path::new(workspace_dir);
    let report_candidates = [
        ws_path.join("ref").join("ref_report.md"),
        ws_path.join("ref").join("extracted").join("ref_report.md"),
        ws_path
            .join("workspace")
            .join("ref")
            .join("extracted")
            .join("ref_report.md"),
    ];
    let style_candidates = [
        ws_path.join("ref").join("extracted").join("style.json"),
        ws_path.join("ref").join("style.json"),
        ws_path
            .join("workspace")
            .join("ref")
            .join("extracted")
            .join("style.json"),
    ];

    let target_report = report_candidates.into_iter().find(|p| p.exists());
    let target_style = style_candidates.into_iter().find(|p| p.exists());

    let mut sections = Vec::new();
    if let Some(report_path) = target_report {
        if let Ok(bp_text) = std::fs::read_to_string(&report_path) {
            if !bp_text.trim().is_empty() {
                sections.push(bp_text.trim().to_string());
            }
        }
    }
    if let Some(style_path) = target_style {
        if let Ok(raw) = std::fs::read_to_string(&style_path) {
            let compact = summarize_style_json_compact(&raw, STYLE_JSON_SOFT_CAP_CHARS);
            if !compact.is_empty() {
                sections.push(format!("Structured style.json:\n{}", compact));
            }
        }
    }

    if sections.is_empty() {
        if !crate::film::project_registry::is_hypothetical_or_planning_question(prompt_text) {
            let ref_dir = ws_path.join("ref");
            let saved_refs: Vec<String> = [
                "ref_pinterest.mp4",
                "ref_tiktok.mp4",
                "ref_youtube.mp4",
                "ref_pinterest_contact_sheet.jpg",
                "ref_tiktok_contact_sheet.jpg",
                "ref_youtube_contact_sheet.jpg",
                "ref_pinterest.jpg",
            ]
            .iter()
            .filter(|name| ref_dir.join(name).is_file())
            .map(|name| format!("ref/{}", name))
            .collect();
            if !saved_refs.is_empty() {
                return Some(format!(
                    "[Active Video Reference Analysis (Saved Media)]: Reference files already exist at workspace root: [{}]. Run `extract_video_reference` and `read_filmstrip` first, verify Component Gallery QC before full assembly, and perform at least 1 visual polish pass before `render_video`. Skip `film_audio` when the user asked for no audio.",
                    saved_refs.join(", ")
                ));
            }
        }
        return None;
    }

    if crate::film::project_registry::is_hypothetical_or_planning_question(prompt_text) {
        return Some(format!(
            "[Active Video Reference Analysis (Read-Only Context)]:\n\"\"\"\n{}\n\"\"\"\n\
            [NOTE: The user is asking a planning/methodology question — answer directly in text using the extracted metrics above. Do NOT create files, scaffold projects, or generate audio until the user asks you to build.]",
            sections.join("\n\n---\n\n")
        ));
    }

    Some(format!(
        "[Active Video Reference Blueprint]:\n\"\"\"\n{}\n\"\"\"\n\
        GUIDELINES WHEN PRODUCING FROM REFERENCE:\n\
        1. AE-GRADE CRAFT KIT & ASSET REALISM: Inspect keyframes (`read_filmstrip`, `sample_ref_region`, `inspect_ref_frame`), then build a dedicated Style Craft Kit (`script/<slug>-kit.js` + `kit.json` + semantic `story.json`/`director.json`) matching the reference's aspect ratio at crisp HD (`>= 720x1280` for 9:16 or `>= 1280x720` for 16:9). Use `fetch_web_image` (transparent cutout PNGs stored in `img/`) or `/script/three.min.js` for photorealistic/organic/3D subjects (NEVER hand-sketch photorealistic subjects with flat 2D lines). Load Google Fonts `<link>` matching reference typography and use `window.AM` (`AM.ease.aeGlide`, `AM.ease.aeSnap`, `AM.drawBlurRevealText`, `AM.renderFrameWithTransitions`) instead of plain `smoothstep` + abrupt hard-cuts. (`ref/` and `ref/extracted/*` live at workspace root, NOT inside `projects/<slug>/ref/`.)\n\
        2. ON-POINT SFX (`window.__audioEvents`) & AUDIO OPT-IN: Skip audio completely ONLY if the user explicitly asks for no audio (e.g. 'ga perlu audio', 'no audio', 'silent', or Microstock mode). Otherwise, ALWAYS compute `window.__audioEvents = [[timeSec, kind, gain], ...]` directly from exact animation/transition timestamps inside the kit (`pop`, `tick`, `burst`, `whoosh`, `soft-whoosh`, `thud`, `ding`, `sparkle`, `notif`, `fold`, `door`, `boing`, `footstep`) and support optional per-shot `sfx: [{{ time, type, volume }}]` overrides in `story.json`/`director.json` so live Studio preview and `render_video` MP4 both play synced cinematic SFX. Call `film_audio` when VO narration or BGM is desired.\n\
        3. SIDE-BY-SIDE QC & MANDATORY POLISH (v1 -> v2): Expose `window.__filmMeta`, deterministic `window.renderAt(t)`, and `window.__ready = true` (NEVER paste `ref/ref_*` images directly as a backdrop). Render and inspect a **2-column side-by-side Component Gallery QC** (`assets/kit-gallery.jpg`: `REF crop` left vs `YOU component` right) before scene assembly, then run `capture_film_preview({{ compareToReference: true }})`, inspect `comparison_strip.jpg`, and perform **at least 1 dedicated visual polish iteration (v1 -> v2)** fixing asset realism, font/scale match, and transitions BEFORE `render_video`.",
        sections.join("\n\n---\n\n")
    ))
}

/// Resolves `@filename` mentions in prompt into file context.
pub fn resolve_mentioned_files(workspace_dir: &str, prompt_text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for word in prompt_text.split_whitespace() {
        if let Some(m) = word.strip_prefix('@') {
            let clean_m =
                m.trim_matches(|c: char| !c.is_alphanumeric() && c != '.' && c != '_' && c != '-');
            if !clean_m.is_empty() {
                let candidate = Path::new(workspace_dir).join(clean_m);
                if candidate.is_file() {
                    if let Ok(content) = std::fs::read_to_string(&candidate) {
                        let snippet: String = content.chars().take(8000).collect();
                        out.push(format!(
                            "[Explicitly Mentioned Workspace File: {}]:\n\"\"\"\n{}\n\"\"\"",
                            clean_m,
                            snippet.trim()
                        ));
                    } else {
                        out.push(format!(
                            "[Explicitly Mentioned Workspace File: {} (binary document present in active folder)]",
                            clean_m
                        ));
                    }
                }
            }
        }
    }
    out
}

/// Returns the active `projects/<slug>/` instruction block for subagents (e.g. `audio-director`).
pub fn resolve_active_project_note(workspace_dir: &str) -> Option<String> {
    if workspace_dir.trim().is_empty() {
        return None;
    }
    let state = crate::film::project_registry::list_studio_projects(Path::new(workspace_dir));
    let slug = state.active_project?;
    let proj = state.projects.into_iter().find(|p| p.id == slug)?;
    Some(format!(
        "ACTIVE VIDEO PROJECT SUBFOLDER: {rel}/ (Title: \"{title}\")\n\
        - Write ALL files for this video inside `{rel}/` (e.g. `{rel}/audio/scene1.wav`, `{rel}/audio/scene1.words.json`, `{rel}/audio/sfx_*.json`, `{rel}/index.html`, `{rel}/script/scene1.js`).\n\
        - Do NOT write scene or audio files into the workspace root.",
        rel = proj.relative_path,
        title = proj.title
    ))
}

/// Dynamically detects audio preset commands (`/audio:<style>`, `/preset:<style>`, `/voice:<style>`)
/// and loads the corresponding voice styling directives.
pub fn resolve_voice_preset_command(prompt_text: &str) -> Option<String> {
    let mut requested_style = None;
    for token in prompt_text.split_whitespace() {
        let t = token.trim();
        if let Some(rest) = t.strip_prefix('/') {
            let lower = rest.to_lowercase();
            if let Some(s) = lower
                .strip_prefix("audio:")
                .or_else(|| lower.strip_prefix("audio="))
                .or_else(|| lower.strip_prefix("voice:"))
                .or_else(|| lower.strip_prefix("voice="))
                .or_else(|| lower.strip_prefix("preset:"))
                .or_else(|| lower.strip_prefix("preset="))
            {
                let clean = s.trim_matches(|c: char| !c.is_alphanumeric() && c != '-' && c != '_');
                if !clean.is_empty() {
                    requested_style = Some(clean.to_string());
                    break;
                }
            }
        }
    }

    let style_key = requested_style?;
    let root = crate::paths::project_root();
    let presets_path = root
        .join("core")
        .join("voicebox")
        .join("presets")
        .join("presets.json");
    if !presets_path.is_file() {
        return None;
    }

    let content = std::fs::read_to_string(&presets_path).ok()?;
    let json_val: serde_json::Value = serde_json::from_str(&content).ok()?;
    let styles_obj = json_val.get("presets")?.get("aetheria")?.get("styles")?;

    let effective_key = match style_key.as_str() {
        "default" | "pocketmyth" | "pm" => "default1",
        "clean" => "default2",
        other => other,
    };

    if let Some(style_data) = styles_obj.get(effective_key) {
        let label = style_data
            .get("label")
            .and_then(|v| v.as_str())
            .unwrap_or(effective_key);
        let instruction = style_data
            .get("controlInstruction")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let cfg = style_data
            .get("cfgValue")
            .and_then(|v| v.as_f64())
            .unwrap_or(1.48);

        return Some(format!(
            "[Active Voicebox Audio Preset Directive: /audio:{effective_key}]:\n\"\"\"\n\
            NARRATOR VOICE STYLE: {label}\n\
            CONTROL INSTRUCTION: \"{instruction}\"\n\
            CFG VALUE: {cfg:.2}\n\
            \"\"\"\n\
            MANDATORY RULES FOR AUDIO GENERATION:\n\
            1. When calling `voicebox_speak`, pass:\n\
               - voice: \"aetheria\"\n\
               - style: \"{effective_key}\"\n\
            2. When producing video scenes, deliver narration with this exact tone ({label})."
        ));
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summarize_style_json_compact_preserves_all_scenes_when_exceeding_6000_chars() {
        let scenes: Vec<serde_json::Value> = (1..=12)
            .map(|idx| {
                serde_json::json!({
                    "index": idx,
                    "id": format!("scene_{idx}"),
                    "start": (idx - 1) as f64 * 1.5,
                    "end": idx as f64 * 1.5,
                    "duration": 1.5,
                    "durationFrames": 45,
                    "keyframe": format!("ref/extracted/frames/ref_scene_{idx:02}.jpg"),
                    "motion": "kinetic_slide",
                    "motionEnergy": 0.42,
                    "layout": {
                        "visual_archetype": "bento_card",
                        "palette": {
                            "bgHex": "#101218",
                            "surfaceHex": "#1A1E28",
                            "textHex": "#F5F7FA",
                            "accentHex": "#F59E0B",
                            "extractedColors": ["#101218", "#1A1E28", "#F5F7FA", "#F59E0B", "#38BDF8", "#A78BFA"]
                        },
                        "hero": [format!("Headline Scene {idx}")],
                        "regions": (0..6).map(|r| serde_json::json!({
                            "kind": if r == 0 { "text" } else { "card" },
                            "zone": "hero",
                            "text": format!("Scene {idx} box {r} description with extended metadata padding to bloat JSON size"),
                            "x": 0.1,
                            "y": 0.2,
                            "w": 0.8,
                            "h": 0.15,
                            "px": [108, 384, 864, 288],
                            "fillHex": "#1A1E28"
                        })).collect::<Vec<_>>()
                    }
                })
            })
            .collect();
        let raw = serde_json::to_string_pretty(&serde_json::json!({
            "sourceVideo": "long_ref.mp4",
            "totalDuration": 18.0,
            "fps": 30,
            "width": 1080,
            "height": 1920,
            "aspectRatio": "9:16",
            "scenes": scenes,
        }))
        .unwrap();
        assert!(
            raw.chars().count() > 8000,
            "test fixture should exceed 6000 chars"
        );

        let compact = summarize_style_json_compact(&raw, 7000);
        let parsed: serde_json::Value =
            serde_json::from_str(&compact).expect("compacted style.json must remain valid JSON");
        let parsed_scenes = parsed["scenes"].as_array().unwrap();
        assert_eq!(parsed_scenes.len(), 12);
        assert_eq!(parsed_scenes[11]["id"], "scene_12");
    }
}
