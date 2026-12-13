//! `grease_pencil` tool schema definition.
use serde_json::{json, Value};

pub fn grease_pencil_tool_definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "grease_pencil",
            "description": "Grease Pencil 2D-in-3D datablocks (Blender parity K-GP1..K-GP28): create/evaluate layered keyframed strokes and export SVG/PDF/GLB.",
            "parameters": {
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["describe", "create", "evaluate", "export_svg", "export_pdf", "export_glb", "import_svg"],
                        "description": "Operation: `describe` capabilities, `create` validate/write a datablock JSON, `evaluate` sampled strokes at a frame, `export_*` write files, `import_svg` parse SVG paths into a datablock."
                    },
                    "datablock": {
                        "type": "object",
                        "description": "Inline GreasePencilDatablock JSON (`name`, `layers[{name,opacity,hide,frames}]`, `materials`)."
                    },
                    "inputPath": { "type": "string", "description": "Workspace-relative `.gp.json` (or `.svg` for import_svg) input file." },
                    "outputPath": { "type": "string", "description": "Workspace-relative output file (`.gp.json`, `.svg`, `.pdf`, `.glb`)." },
                    "frame": { "type": "integer", "description": "GP frame number for evaluate/export (default 0)." },
                    "svg": { "type": "string", "description": "Inline SVG source for `import_svg` (alternative to inputPath)." },
                    "name": { "type": "string", "description": "Datablock name for `import_svg` (default `imported`)." }
                },
                "required": ["action"]
            }
        }
    })
}
