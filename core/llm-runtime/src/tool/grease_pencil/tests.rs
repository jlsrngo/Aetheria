use super::{execute_grease_pencil, grease_pencil_tool_definition};
use serde_json::json;

fn temp_workspace(tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!("gp_tool_test_{}_{}", std::process::id(), tag));
    std::fs::create_dir_all(&dir).unwrap();
    dir.to_string_lossy().to_string()
}

#[test]
fn grease_pencil_tool_create_evaluate_export_import_roundtrip() {
    let ws = temp_workspace("roundtrip");
    let datablock = json!({
        "name": "hero",
        "layers": [{
            "name": "ink",
            "opacity": 1.0,
            "hide": false,
            "frames": {
                "0": {
                    "frameNumber": 0,
                    "strokes": [{
                        "points": [
                            {"co": [0.0, 0.0, 0.0], "pressure": 1.0, "radius": 0.05},
                            {"co": [1.0, 0.5, 0.0], "pressure": 1.0, "radius": 0.05},
                            {"co": [2.0, 0.0, 0.0], "pressure": 1.0, "radius": 0.05}
                        ],
                        "materialIndex": 0,
                        "cyclic": false
                    }]
                }
            }
        }],
        "materials": ["pencil"]
    });
    let created = execute_grease_pencil(
        &ws,
        &json!({
            "action": "create",
            "datablock": datablock,
            "outputPath": "hero.gp.json"
        }),
    );
    assert_eq!(created["ok"], json!(true), "{created}");
    assert_eq!(created["totalStrokes"], json!(1));

    let evaluated = execute_grease_pencil(
        &ws,
        &json!({ "action": "evaluate", "inputPath": "hero.gp.json", "frame": 0 }),
    );
    assert_eq!(evaluated["ok"], json!(true), "{evaluated}");
    assert_eq!(evaluated["strokes"][0]["points"].as_array().unwrap().len(), 3);

    let exported = execute_grease_pencil(
        &ws,
        &json!({
            "action": "export_svg",
            "inputPath": "hero.gp.json",
            "outputPath": "hero.svg",
            "frame": 0
        }),
    );
    assert_eq!(exported["ok"], json!(true), "{exported}");
    let svg_path = std::path::Path::new(&ws).join("hero.svg");
    assert!(svg_path.exists());

    let imported = execute_grease_pencil(
        &ws,
        &json!({ "action": "import_svg", "inputPath": "hero.svg", "name": "roundtrip" }),
    );
    assert_eq!(imported["ok"], json!(true), "{imported}");
    assert_eq!(imported["totalStrokes"], json!(1));

    let def = grease_pencil_tool_definition();
    assert_eq!(def["function"]["name"], json!("grease_pencil"));
}
