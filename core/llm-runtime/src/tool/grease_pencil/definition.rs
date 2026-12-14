//! `grease_pencil` tool schema definition.
use serde_json::{json, Value};

pub fn grease_pencil_tool_definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "grease_pencil",
            "description": "Grease Pencil 2D-in-3D datablocks (Blender parity K-GP1..K-GP28): create/evaluate/edit layered keyframed strokes, apply modifiers & shader FX, run boolean/flood-fill/lineart ops, and export SVG/PDF/multipage-PDF/GLB.",
            "parameters": {
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": [
                            "describe",
                            "create",
                            "evaluate",
                            "export_svg",
                            "export_pdf",
                            "export_multipage_pdf",
                            "export_glb",
                            "import_svg",
                            "add_layer",
                            "add_stroke",
                            "add_modifier",
                            "add_shader_fx",
                            "duplicate_frames",
                            "erase_stroke",
                            "sculpt_stroke",
                            "boolean_strokes",
                            "flood_fill",
                            "lineart_mesh"
                        ],
                        "description": "Operation: `describe` capabilities, `create`/`evaluate` datablocks, `add_layer`/`add_stroke`/`add_modifier`/`add_shader_fx`/`duplicate_frames`/`erase_stroke`/`sculpt_stroke`/`boolean_strokes`/`flood_fill`/`lineart_mesh` edit/generate strokes, `export_*` write files, `import_svg` parse SVG into a datablock."
                    },
                    "datablock": {
                        "type": "object",
                        "description": "Inline GreasePencilDatablock JSON (`name`, `layers[{name,opacity,hide,frames}]`, `materials`, `modifierStack`, `shaderFx`, `onion`)."
                    },
                    "inputPath": { "type": "string", "description": "Workspace-relative `.gp.json` (or `.svg` for import_svg) input file." },
                    "outputPath": { "type": "string", "description": "Workspace-relative output file (`.gp.json`, `.svg`, `.pdf`, `.glb`)." },
                    "frame": { "type": "integer", "description": "GP frame number for evaluate/edit/export (default 0)." },
                    "frames": {
                        "type": "array",
                        "items": { "type": "integer" },
                        "description": "Frame list for `duplicate_frames` or `export_multipage_pdf`."
                    },
                    "svg": { "type": "string", "description": "Inline SVG source for `import_svg` (alternative to inputPath)." },
                    "name": { "type": "string", "description": "Datablock name for `import_svg`/`lineart_mesh` (default `imported`/`lineart`)." },
                    "layer": {
                        "description": "Layer object (`{name, opacity, hide, blendMode, ...}`) for `add_layer`, or layer name string."
                    },
                    "layerName": { "type": "string", "description": "Target layer name for stroke/frame/edit operations." },
                    "stroke": {
                        "type": "object",
                        "description": "Stroke object (`points`, `materialIndex`, `cyclic`, `curveType`, `fillColor`, `fillOpacity`, ...) for `add_stroke`."
                    },
                    "modifier": {
                        "type": "object",
                        "description": "GpModifier (`{kind, ...}`) or GpModifierEntry (`{modifier, influence}`) for `add_modifier`."
                    },
                    "influence": {
                        "type": "object",
                        "description": "Optional GpInfluence filter for `add_modifier`."
                    },
                    "effect": {
                        "type": "object",
                        "description": "GpShaderFx (`{kind, ...}`) or GpShaderFxEntry (`{effect, enabled}`) for `add_shader_fx`."
                    },
                    "enabled": { "type": "boolean", "description": "Enable flag for `add_shader_fx` (default true)." },
                    "offset": { "type": "integer", "description": "Frame offset for `duplicate_frames` (default 1)." },
                    "center": {
                        "type": "array",
                        "items": { "type": "number" },
                        "description": "3D brush center `[x, y, z]` for `erase_stroke`/`sculpt_stroke`."
                    },
                    "radius": { "type": "number", "description": "Brush radius in meters for `erase_stroke`/`sculpt_stroke`." },
                    "mode": { "type": "string", "description": "Brush/op mode (`hard|soft|stroke|keep_caps` for erase; `smooth|thickness|strength|randomize|grab|push|pinch|twist|clone` for sculpt; `union|intersection|difference|xor` for boolean)." },
                    "strength": { "type": "number", "description": "Sculpt brush strength." },
                    "delta": {
                        "type": "array",
                        "items": { "type": "number" },
                        "description": "3D drag/clone offset `[x, y, z]` for `sculpt_stroke`."
                    },
                    "axis": {
                        "type": "array",
                        "items": { "type": "number" },
                        "description": "3D twist axis `[x, y, z]` for `sculpt_stroke`."
                    },
                    "seed": { "description": "Random seed (integer) for `sculpt_stroke`, or 3D seed `[x, y, z]` for `flood_fill`." },
                    "op": { "type": "string", "description": "Boolean op (`union`, `intersection`, `difference`, `xor`) for `boolean_strokes`." },
                    "strokeA": { "type": "object", "description": "First closed stroke for `boolean_strokes`." },
                    "strokeB": { "type": "object", "description": "Second closed stroke for `boolean_strokes`." },
                    "strokeIndexA": { "type": "integer", "description": "Index of first stroke in target layer/frame for `boolean_strokes`." },
                    "strokeIndexB": { "type": "integer", "description": "Index of second stroke in target layer/frame for `boolean_strokes`." },
                    "replace": { "type": "boolean", "description": "Replace source strokes when writing boolean result back to layer." },
                    "leakSize": { "type": "number", "description": "Leak threshold for `flood_fill` (default 0.0)." },
                    "cellSize": { "type": "number", "description": "Grid cell size for `flood_fill` (default 0.05)." },
                    "fillColor": {
                        "type": "array",
                        "items": { "type": "number" },
                        "description": "RGBA fill color `[r, g, b, a]` for `flood_fill`."
                    },
                    "mesh": { "type": "object", "description": "Inline mesh (`{vertices, faces}` or `PolyMesh` JSON) for `lineart_mesh`." },
                    "formaScript": { "type": "string", "description": "Forma-Pipe script evaluated into a 3D mesh for `lineart_mesh`." },
                    "meshPath": { "type": "string", "description": "Workspace-relative `.json` or `.forma` mesh source for `lineart_mesh`." },
                    "cameraEye": {
                        "type": "array",
                        "items": { "type": "number" },
                        "description": "Camera eye `[x, y, z]` for `lineart_mesh` (default `[0, 0, 5]`)."
                    },
                    "lineartParams": { "type": "object", "description": "Optional `GpLineArtParams` JSON for `lineart_mesh`." }
                },
                "required": ["action"]
            }
        }
    })
}
