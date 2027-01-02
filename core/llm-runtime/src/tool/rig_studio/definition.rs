use serde_json::{json, Value};

pub fn rig_studio_tool_definition() -> Value {
    let mut props = match json!({
        "action": {
            "type": "string",
            "enum": ["describe", "forma_pipe", "forma_tx", "forma_inspect", "forma_export", "geo_nodes", "analyze_reference", "measure_reference", "critique_render", "review_model", "universal_build", "unified_character", "unified_set_motion", "unified_render_video"],
            "description": "Operation: `describe`, Forma tools (`forma_pipe`, `forma_tx`, `forma_inspect`, `forma_export`), `geo_nodes` (non-destructive procedural `GeometryNodeGraph` evaluation & GLB export), `analyze_reference`, `measure_reference` (pure-Rust image -> MeasureDoc JSON + compiled Tahap B SemanticConstraints + optional `derivedSpec` via `parametric_maps.json`), `critique_render` (pure-Rust Critic comparing reference vs render PNG on mask IoU, per-height slice deltas, and landmark L2 errors), `review_model`, `universal_build`, `unified_character`, `unified_set_motion`, and `unified_render_video`."
        },
        "topic": { "type": "string", "enum": ["capabilities", "styles", "packs", "constraint_packs", "plan", "forma_pipe", "geo_nodes", "character_forma", "forma_compact", "forma_gbnf", "material", "deform", "curves", "uv", "remesh", "scene", "print"], "description": "For `describe`: compact engine topic, constraint packs catalog (`packs`), `geo_nodes` schema, or Forma progressive spec topic." }
    }) {
        Value::Object(map) => map,
        _ => serde_json::Map::new(),
    };
    if let Value::Object(extra_forma) = json!({
        "graph": { "type": "object", "description": "For `geo_nodes`: non-destructive `GeometryNodeGraph` JSON (`{ nodes: { id: { kind, ... } }, outputNode }`)." },
        "graphs": { "type": "object", "description": "For `geo_nodes`: multi-part map `{ partName: GeometryNodeGraph }` evaluated in order with prior parts available as `external_mesh` inputs." },
        "timeS": { "type": "number", "description": "For `geo_nodes`: optional evaluation timestamp in seconds (default 0.0)." },
        "script": { "type": "string", "description": "For `forma_pipe` / `forma_export`: Forma-Pipe (`Dialect::Pipe`) or Compact DSL (`Dialect::Compact`) script. COORDINATE SYSTEM IS STRICTLY Z-UP (+X right, +Y depth/forward, +Z up; floor is Z=0). All primitives (`box(sx,sy,sz)`, `cyl(r,h,axis=z)`) are centered at origin and aligned to Z-up; use `z0=Z` or `at=(x,y,z)` to place vertically along Z. NEVER treat Y as height — GLB export automatically converts Z-up -> glTF Y-up." },
        "dialect": { "type": "string", "enum": ["pipe", "compact"], "description": "For `forma_pipe`: DSL dialect (`pipe` default)." },
        "strict": { "type": "boolean", "description": "For `forma_pipe`: reject non-manifold / non-watertight solids (default true)." },
        "session": { "type": "boolean", "description": "For `forma_pipe`: reuse persistent workspace Forma session across calls (default true; false = ephemeral)." },
        "assets": { "type": "array", "items": { "type": "string" }, "description": "Workspace-relative asset paths preloaded into Forma session memory for `load(...)`." },
        "txAction": { "type": "string", "enum": ["checkpoint", "rollback", "undo", "reset", "status"], "description": "For `forma_tx`: transaction command on the workspace Forma session." },
        "tag": { "type": "string", "description": "For `forma_tx` (`checkpoint`/`rollback`): snapshot tag name." },
        "lint": { "type": "boolean", "description": "For `forma_inspect`: run full scene lint on the active workspace Forma session." },
        "scene": { "type": "boolean", "description": "For `forma_pipe` / `forma_export`: export all named parts as a multi-part scene." },
        "part": { "type": "string", "description": "Optional part name to inspect/export from Forma scene." },
        "inputPath": { "type": "string", "description": "Workspace-relative `.glb`/`.obj`/`.stl` or reference image file for `forma_inspect`, `forma_export`, `analyze_reference`, or `measure_reference`." },
        "sideImagePath": { "type": "string", "description": "Optional workspace-relative side-profile reference image for `measure_reference` to measure real `depthRatio` (multi-view)." },
        "referencePath": { "type": "string", "description": "Optional workspace-relative reference mesh (for `forma_inspect`) or reference image (for `measure_reference` / `critique_render`)." },
        "comparePath": { "type": "string", "description": "Optional workspace-relative rendered preview PNG for `analyze_reference` / `critique_render` silhouette IoU comparison." },
        "renderPath": { "type": "string", "description": "Workspace-relative rendered preview PNG for `critique_render` comparison against `referencePath`." },
        "targetPart": { "type": "string", "description": "For `measure_reference`: target ConstructionIr component ID to bind compiled slice/aspect constraints (default `body`)." },
        "referenceHeightM": { "type": "number", "description": "For `measure_reference`: real-world height in meters for the reference subject (default `1.0`)." },
        "deriveBuilder": { "type": "string", "description": "For `measure_reference`: registered parametric builder ID from `parametric_maps.json` to derive a `derivedSpec` JSON payload for `GeometryIntent::ParametricSpec`." },
        "specOverrides": { "type": "object", "description": "For `measure_reference`: optional JSON field overrides merged into `derivedSpec`." },
        "landmarks": { "type": "object", "description": "Optional normalized 2D landmark overrides/extensions `{ name: [u, v] }` for `measure_reference` (merged on top of auto-extracted geometric silhouette landmarks `top`, `bottom`, `mid_l/r`, `widest_l/r`, `narrowest_l/r`)." },
        "referenceLandmarks": { "type": "object", "description": "Optional reference 2D landmark map `{ name: [u, v] }` for `critique_render`." },
        "renderLandmarks": { "type": "object", "description": "Optional rendered 2D landmark map `{ name: [u, v] }` for `critique_render`." },
        "previousScore": { "type": "number", "description": "Optional previous score (`qualityScore` for `review_model` or `convergence.score` for `critique_render`) to compute `scoreDelta` and convergence/rollback recommendation (`CONVERGED` / `CONTINUE` / `STOP_NO_IMPROVEMENT` / `ROLLBACK_REGRESSION`)." },
        "minImprovement": { "type": "number", "description": "Optional minimum composite score gain for `critique_render` convergence tracking before flagging `STOP_NO_IMPROVEMENT` (default `0.005`)." },
        "outputPath": { "type": "string", "description": "Workspace-relative destination file for `forma_export` / `unified_character` / `unified_render_video` (`.glb`, `.obj`, `.stl`, `.step`, `.3mf`, `.svg`, `.png`, `.blend`, `.mp4`)." },
        "outputPaths": { "type": "array", "items": { "type": "string" }, "description": "Batch workspace-relative destination files for `forma_pipe` / `forma_export`." },
        "outputFormat": { "type": "string", "enum": ["glb", "obj", "stl", "step", "3mf", "svg", "png", "blend"], "description": "Target export format for `forma_export` or `forma_pipe`." },
        "unit": { "type": "string", "enum": ["m", "cm", "mm", "um", "in", "ft"], "description": "Model unit for Forma inspection/export (default `m`)." },
        "size": { "type": "integer", "description": "Optional PNG preview resolution for `forma_export` / `forma_pipe` (default 256)." },
        "view": { "type": "string", "description": "Optional preview view angle (`iso`, `front`, `top`, `side`) for `forma_export`." }
    }) {
        props.extend(extra_forma);
    }
    if let Value::Object(extra_universal) = json!({
        "constructionIr": {
            "type": "object",
            "description": "Required for `universal_build` and production `unified_character`: structured domain-agnostic `ConstructionIr` JSON (`objectId`, `description`, `unit`, `materials`, `roles`, `anchors`, `packs`, `overallBounds`, `overallBoundsTolerance`, `components`, `constraints`, optional `referenceHints`). Returns structured `constraintResults` (`id`, `kind`, `measured`, `targetMin`, `targetMax`, `error`, `passed`, `hint`); call `describe(topic: \"packs\")` to list available data-driven constraint packs."
        },
        "materialPath": {
            "type": "string",
            "description": "Optional workspace-relative `.material.json` document applied during material baking."
        },
        "materialDoc": {
            "type": "string",
            "description": "Optional inline `MaterialDocument` JSON string applied during `unified_character` material baking."
        },
        "stylePack": {
            "type": "string",
            "description": "Optional StylePack ID (see `describe(topic: \"styles\")`) or workspace-relative `.style.json` applied during `unified_character`."
        },
        "rigScript": {
            "type": "string",
            "description": "Optional custom Rig-Lang script (skeleton, IK chains, constraints, `bind_gvb`) applied during `unified_character`."
        },
        "motionDoc": {
            "description": "Optional `aetheria.universal-motion/v1` JSON object or JSON string compiled and baked via Motion Core into `UnifiedScene` (`unified_character` or `unified_set_motion`)."
        },
        "ragdollEnabled": {
            "type": "boolean",
            "description": "For `unified_character`: enable JoltPhysics articulated ragdoll simulation (default false)."
        },
        "conditionAll": {
            "type": "boolean",
            "description": "For `unified_character`: run Hullyeah topological repair on all entities instead of only primary structural entities (default false)."
        },
        "prompt": {
            "type": "string",
            "description": "For `unified_character`: natural-language action description applied on top of `constructionIr`."
        },
        "useDemoFixture": {
            "type": "boolean",
            "description": "For `unified_character`: explicit opt-in (`false` by default) to build the isolated 17-part humanoid demo fixture when `constructionIr` is omitted."
        },
        "sequence": {
            "type": "object",
            "description": "For `unified_character`: explicit `CharacterActionSequence` JSON (`actor`, `duration`, `sequence`)."
        },
        "conditionTorso": {
            "type": "boolean",
            "description": "For `unified_character`: run generalized Hullyeah conditioning on primary structural parts (torso/chest/body/head/chassis or largest part; default true)."
        },
        "bakeMaterials": {
            "type": "boolean",
            "description": "For `unified_character`: bake Material Core PBR maps (default true)."
        },
        "sceneId": {
            "type": "string",
            "description": "For `unified_set_motion` / `unified_render_video`: registered `UnifiedScene` ID returned by `unified_character` or `/api/studio/unified/build`."
        },
        "width": { "type": "integer", "description": "For `unified_render_video`: video width in pixels (default 720, even)." },
        "height": { "type": "integer", "description": "For `unified_render_video`: video height in pixels (default 720, even)." },
        "fps": { "type": "integer", "description": "For `unified_render_video`: frame rate (default 24, max 60)." },
        "duration": { "type": "number", "description": "For `unified_render_video`: clip duration in seconds (default scene motion duration)." },
        "backend": { "type": "string", "enum": ["wgpu", "jolteon_cpu"], "description": "For `unified_render_video`: 3D render backend (`wgpu` fast GPU default or `jolteon_cpu` offline OpenPBR)." },
        "cameraOrbitDeg": { "type": "number", "description": "For `unified_render_video`: starting camera orbit angle in degrees (default 0)." },
        "cameraEndOrbitDeg": { "type": "number", "description": "For `unified_render_video`: optional ending camera orbit angle in degrees for smooth turntable/camera motion." },
        "lookdevFx": { "type": "object", "description": "Optional `NprV3Settings` JSON (`extraLights`, `iblIntensity`, `ssaoStrength`, `bloomStrength`, `dofStrength`, `pcssSoftness`, `agxTonemap`) for `unified_character` lookdev." },
        "visemeTrack": { "type": "array", "description": "Optional phoneme lip-sync track `[[timeS, phoneme, intensity], ...]` (`A|E|I|O|U|M|F|rest`)." },
        "audioTracks": {
            "type": "array",
            "description": "For `unified_render_video`: optional workspace-relative audio/SFX/voice tracks (`[{ path, startS, volume }]`) muxed directly into the MP4.",
            "items": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "startS": { "type": "number" },
                    "volume": { "type": "number" }
                },
                "required": ["path"]
            }
        }
    }) {
        props.extend(extra_universal);
    }
    json!({
        "type": "function",
        "function": {
            "name": "rig_studio",
            "description": "Drives Aetheria's single-authority 3D engine pipeline (ConstructionIr -> Sculta/Forma -> Hullyeah -> BoneDry/RigCore -> Motion Core -> Material Core -> Jolteon/wgpu Render -> GLB). Forma/Sculta uses strictly Z-up coordinates (+X width, +Y depth, +Z height, floor at Z=0); GLB export converts Z-up to glTF Y-up automatically. Do not mix Y-up and Z-up. For characters/skeletons, carve recessed eye/nose sockets with boolean cut(...), sculpt flat contours with extrude2d(...), and build articulated fingers/toes with tube(...) rather than blocky boxes.",
            "parameters": {
                "type": "object",
                "properties": Value::Object(props),
                "required": ["action"]
            }
        }
    })
}
