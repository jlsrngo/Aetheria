use serde_json::{json, Value};

use super::forma::execute_forma_studio_action;
use super::unified_character::execute_unified_character_action;
use super::unified_motion::execute_unified_set_motion_action;
use super::unified_render_video::execute_unified_render_video_action;
use super::universal_build::execute_universal_build_action;

pub async fn execute_rig_studio(workspace_dir: &str, args: &Value) -> Value {
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("describe")
        .trim()
        .to_ascii_lowercase();

    match action.as_str() {
        "describe" => {
            if let Some(topic) = args
                .get("topic")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if topic.eq_ignore_ascii_case("capabilities") {
                    return json!({
                        "ok": true,
                        "topic": "capabilities",
                        "engines": [
                            "geometry (Forma/Sculta Geometry, Modifiers, Stroke FX)",
                            "conditioning (Hullyeah Mesh Repair, Remesh, UV Packing)",
                            "rigging (BoneDry + Rig Core, IK, DQS Skinning, Shape Keys)",
                            "motion (Motion IR, JoltPhysics, XPBD Cloth, Secondary Dynamics)",
                            "material (Material IR & 3D Surface-Signal Baker)",
                            "render-cpu + render-gpu (wgpu & CPU OpenPBR Rendering)"
                        ]
                    });
                }
                if topic.eq_ignore_ascii_case("styles") {
                    let styles: Vec<String> =
                        crate::engine::style_pack::StylePackCatalog::load_embedded()
                            .styles
                            .into_iter()
                            .map(|s| s.id)
                            .collect();
                    return json!({ "ok": true, "topic": "styles", "schema": "aetheria.style/v1", "styles": styles });
                }
                if topic.eq_ignore_ascii_case("packs")
                    || topic.eq_ignore_ascii_case("constraint_packs")
                {
                    let cat =
                        crate::engine::universal_construction::ConstraintPackCatalog::load_embedded(
                        );
                    let packs: Vec<Value> = cat
                        .packs
                        .into_iter()
                        .map(|p| {
                            json!({
                                "id": p.id,
                                "description": p.description,
                                "roles": p.roles,
                                "toleranceLevels": p.tolerance_levels,
                                "constraintCount": p.constraints.len()
                            })
                        })
                        .collect();
                    return json!({
                        "ok": true,
                        "topic": "packs",
                        "packs": packs,
                        "spec": crate::engine::universal_construction::grammar::CONSTRUCTION_CONSTRAINTS_SPEC
                    });
                }
                if topic.eq_ignore_ascii_case("plan") {
                    return json!({ "ok": true, "topic": "plan", "schema": "SceneMotionIntent.scenePlan", "fields": ["actors[{id,preset|blueprintPath,pos,yaw}]", "props[{id,kind,pos,color}]", "beats[{id,t,actor,base,intent,expression}]", "camera", "physics", "style"] });
                }
                if topic.eq_ignore_ascii_case("forma_pipe") {
                    return json!({
                        "ok": true,
                        "topic": "forma_pipe",
                        "spec": crate::engine::bridges::forma_bridge::SPEC_PIPE
                    });
                }
                if topic.eq_ignore_ascii_case("character_forma") {
                    return json!({
                        "ok": true,
                        "topic": "character_forma",
                        "guide": "Use ConstructionIr + UnifiedScene (`unified_character` / `universal_build`) so geometry executes through Sculta/Forma -> Hullyeah -> BoneDry/RigCore -> Motion Core -> Material Core."
                    });
                }
                if topic.eq_ignore_ascii_case("forma_compact") {
                    return json!({ "ok": true, "topic": "forma_compact", "spec": crate::engine::bridges::forma_bridge::SPEC_COMPACT });
                }
                if topic.eq_ignore_ascii_case("forma_gbnf") {
                    return json!({ "ok": true, "topic": "forma_gbnf", "gbnf": crate::engine::bridges::forma_bridge::SPEC_PIPE_GBNF });
                }
                if topic.eq_ignore_ascii_case("material") {
                    return json!({
                        "ok": true,
                        "topic": "material",
                        "spec": material::lang::SPEC_MATERIAL,
                        "gbnf": material::lang::SPEC_MATERIAL_GBNF
                    });
                }
                if topic.eq_ignore_ascii_case("geo_nodes") {
                    return json!({
                        "ok": true,
                        "topic": "geo_nodes",
                        "schema": "GeometryNodeGraph ({ nodes: { id: { kind, ... } }, outputNode })",
                        "organicNodes": [
                            "quad_sphere { radius, subdivisions }",
                            "head_form { height, width_ratio, depth_ratio, jaw_width, chin_width, ... }",
                            "tapered_tube { points, radius, r_start, r_end, mid_scale, aspect, segs, closed }",
                            "smooth_boolean { a, b, op: union|diff|intersect, blend, voxel_size }",
                            "smooth_union { inputs: [...], blend, voxel_size }",
                            "surface_tube { target, points, bbox_relative, dir, offset, offset_start, offset_end, subdivide_path, radius, r_start, r_end, mid_scale, aspect, segs, closed, mirror_x }",
                            "place_on_surface { input, target, at, bbox_relative, dir, offset, align_normal, align_axis, mirror_x }",
                            "surface_recess { input, at, bbox_relative, ray_dir, radii, dir, depth, mirror_x }",
                            "surface_ribbon { target, points, bbox_relative, dir, offset, offset_start, offset_mid, offset_end, project_strength, subdivide_path, width, w_start, w_end, thickness, th_start, th_end, ridges, ridge_depth, ridge_skew, ridge_sharpness, roll_start_deg, roll_end_deg, mirror_x }",
                            "strand_cluster { target, points, bbox_relative, dir, offset, offset_start, offset_mid, offset_end, project_strength, subdivide_path, width, w_start, w_end, thickness, th_start, th_end, strands, radial_segs, aspect, clump_taper, tip_flare, twist_turns, jitter, seed, roll_start_deg, roll_end_deg, mirror_x }",
                            "plane_trim { input, point, bbox_relative, normal, softness, strength, region_radius, mirror_x }",
                            "surface_sculpt { input, mode, at|path, bbox_relative, ray_dir, subdivide_path, radius, strength, dir, invert, falloff, hardness, autosmooth, crease_pinch, taper_start, taper_end, rake_teeth, subdivs, mirror_x }",
                            "mirror_mesh { input, axis: x|y|z, use_clip, merge_threshold, union }",
                            "ellipsoid_recess { input, center, radii, dir, depth, mirror_x }",
                            "sculpt_op { input, mode, at|path, radius, strength, dir, mirror_x, subdivs }",
                            "shrinkwrap { input, target, offset, strength, max_dist, dir, preserve_thickness }",
                            "modifier_stack { input, stack: { modifiers: [...] } }",
                            "transform | subdivide | solidify | mesh_bevel | boolean | join_geometry | set_shade_smooth | set_material_color | mesh_to_volume | volume_to_mesh | sdf_grid_boolean"
                        ]
                    });
                }
                if let Ok(forma_doc) = crate::engine::bridges::forma_bridge::spec_topic(topic) {
                    return json!({ "ok": true, "topic": topic, "spec": forma_doc });
                }
                return json!({
                    "ok": false,
                    "error": format!("[CHECK] Unknown describe topic '{topic}'. Use capabilities | styles | packs | plan | forma_pipe | geo_nodes | character_forma | forma_compact | forma_gbnf | material | deform | curves | uv | remesh | scene | print.")
                });
            }
            json!({
                "ok": true,
                "architecture": "Single-Authority 6-Engine Pipeline (Sculta + Hullyeah + BoneDry + Jolteon + Motion Core + Material Core -> UnifiedScene)",
                "actions": ["describe", "forma_pipe", "forma_tx", "forma_inspect", "forma_export", "geo_nodes", "analyze_reference", "measure_reference", "critique_render", "review_model", "universal_build", "unified_character", "unified_set_motion", "unified_render_video"]
            })
        }
        "analyze_reference" => {
            super::reference_analyzer::execute_analyze_reference_action(workspace_dir, args)
        }
        "measure_reference" => {
            crate::tool::perception::execute_measure_reference_action(workspace_dir, args)
        }
        "critique_render" => {
            crate::tool::perception::execute_critique_render_action(workspace_dir, args)
        }
        "review_model" => super::model_reviewer::execute_review_model_action(workspace_dir, args),
        "forma_pipe" | "forma_tx" | "forma_inspect" | "forma_export" => {
            execute_forma_studio_action(workspace_dir, &action, args)
        }
        "geo_nodes" => super::geo_nodes::execute_geo_nodes_action(workspace_dir, args),
        "universal_build" => execute_universal_build_action(workspace_dir, args),
        "unified_character" => execute_unified_character_action(workspace_dir, args),
        "unified_set_motion" => execute_unified_set_motion_action(args),
        "unified_render_video" => execute_unified_render_video_action(workspace_dir, args),
        other => json!({
            "ok": false,
            "error": format!("Unknown rig_studio action '{}'. Use describe | forma_pipe | forma_tx | forma_inspect | forma_export | geo_nodes | analyze_reference | measure_reference | critique_render | review_model | universal_build | unified_character | unified_set_motion | unified_render_video.", other)
        }),
    }
}
