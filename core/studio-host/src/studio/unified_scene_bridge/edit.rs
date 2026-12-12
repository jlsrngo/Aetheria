//! `POST /api/studio/unified/edit` handler (gizmo, materials, action tracks, brushes).
use crate::engine::unified_scene::ClothBindingSpec;
use axum::{http::StatusCode, response::IntoResponse, Json};
use serde_json::json;

use super::summarize::summarize_entities;
use super::types::{UnifiedEditRequest, UnifiedEditResponse, UnifiedStrokeFxInput};
use scene_core::scene_registry::scene_registry;

fn parse_sculpt_falloff(name: Option<&str>) -> Result<geometry::core::deform::SculptFalloff, String> {
    use geometry::core::deform::SculptFalloff;
    match name
        .unwrap_or("wendland_c2")
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "wendland_c2" | "wendland" | "default" => Ok(SculptFalloff::WendlandC2),
        "smoothstep" => Ok(SculptFalloff::Smoothstep),
        "quadratic" | "quad" => Ok(SculptFalloff::Quadratic),
        "linear" => Ok(SculptFalloff::Linear),
        "sphere" => Ok(SculptFalloff::Sphere),
        "cosine" | "cos" => Ok(SculptFalloff::Cosine),
        "constant" | "flat" => Ok(SculptFalloff::Constant),
        other => Err(format!(
            "[CHECK] Unknown sculpt falloff '{other}' (expected wendland_c2|smoothstep|quadratic|linear|sphere|cosine|constant)"
        )),
    }
}

/// `POST /api/studio/unified/edit` — Live Transform Gizmo (Forma mesh translate/rotate/scale),
/// Material Core parameter inspection/re-baking, and editable `CharacterActionSequence` tracks.
pub async fn handle_unified_edit(Json(req): Json<UnifiedEditRequest>) -> impl IntoResponse {
    let result = tokio::task::spawn_blocking(move || -> Result<UnifiedEditResponse, String> {
        let mut reg = scene_registry()
            .lock()
            .map_err(|_| "Unified scene registry lock poisoned".to_string())?;
        let scene = reg
            .get_mut(&req.scene_id)
            .ok_or_else(|| format!("Unknown unified sceneId '{}'", req.scene_id))?;

        let mut need_rebake = false;
        let mut direct_material_override: Option<(
            String,
            material::BakedMaterialMaps,
            Option<material::ToonOverride>,
        )> = None;
        if let Some(ref eid) = req.entity_id {
            let forma_part = scene
                .entities
                .get(eid)
                .ok_or_else(|| format!("Unknown entityId '{eid}'"))?
                .forma_part
                .clone();
            let poly_arc = scene.session.get_poly_part(&forma_part)?;
            let mut poly = (*poly_arc).clone();
            let mut geom_changed = false;

            // Compute centroid in Forma Z-up space
            let mut cx = 0.0f64;
            let mut cy = 0.0f64;
            let mut cz = 0.0f64;
            if !poly.verts.is_empty() {
                for v in &poly.verts {
                    cx += v.x;
                    cy += v.y;
                    cz += v.z;
                }
                let inv = 1.0 / (poly.verts.len() as f64);
                cx *= inv;
                cy *= inv;
                cz *= inv;
            }
            let center = glam::DVec3::new(cx, cy, cz);

            if let Some([sx, sy, sz]) = req.scale {
                // Studio Y-up scale [sx, sy, sz] -> Forma Z-up [sx, sz, sy]
                let sc = glam::DVec3::new(
                    (sx as f64).clamp(0.2, 5.0),
                    (sz as f64).clamp(0.2, 5.0),
                    (sy as f64).clamp(0.2, 5.0),
                );
                for v in &mut poly.verts {
                    let p = glam::DVec3::new(v.x, v.y, v.z) - center;
                    let q = p * sc + center;
                    v.x = q.x;
                    v.y = q.y;
                    v.z = q.z;
                }
                geom_changed = true;
            }
            if let Some([rx, ry, rz]) = req.rotate_deg {
                // Studio Y-up Euler deg -> Forma Z-up rotation
                let rot = glam::DQuat::from_euler(
                    glam::EulerRot::XYZ,
                    (rx as f64).to_radians(),
                    -(rz as f64).to_radians(),
                    (ry as f64).to_radians(),
                );
                for v in &mut poly.verts {
                    let p = glam::DVec3::new(v.x, v.y, v.z) - center;
                    let q = rot * p + center;
                    v.x = q.x;
                    v.y = q.y;
                    v.z = q.z;
                }
                geom_changed = true;
            }
            if let Some([dx, dy, dz]) = req.translate {
                // Studio Y-up delta [dx, dy, dz] -> Forma Z-up [dx, -dz, dy]
                let dt = geometry::core::math::Vec3::new(dx as f64, -(dz as f64), dy as f64);
                poly.translate(dt);
                geom_changed = true;
            }

            if let Some(ref mat_edit) = req.material {
                if poly.materials.is_empty() {
                    poly.materials.push(geometry::core::mesh::Material {
                        name: eid.clone(),
                        ..Default::default()
                    });
                }
                for m in &mut poly.materials {
                    if let Some([r, g, b]) = mat_edit.base_color {
                        m.color = [
                            r.clamp(0.0, 1.0),
                            g.clamp(0.0, 1.0),
                            b.clamp(0.0, 1.0),
                            m.color[3],
                        ];
                    }
                    if let Some(met) = mat_edit.metallic {
                        m.metallic = met.clamp(0.0, 1.0);
                    }
                    if let Some(rgh) = mat_edit.roughness {
                        m.roughness = rgh.clamp(0.04, 1.0);
                    }
                }
                // Ensure UVs exist before baking Material Core textures (e.g. if scene was built with bakeMaterials=false)
                let missing_uvs = poly.faces.is_empty()
                    || poly
                        .faces
                        .iter()
                        .any(|f| f.uvs.is_empty() || f.uvs.len() != f.verts.len());
                if missing_uvs {
                    let _ = geometry::core::uv::unwrap_lscm(&mut poly, 45.0, 0.015);
                }
                // Update MaterialSystem live & propagate explicit roughness/metallic overrides into baked ORM channels
                let new_color = poly
                    .materials
                    .first()
                    .map(|m| [m.color[0], m.color[1], m.color[2]])
                    .unwrap_or([0.75, 0.75, 0.78]);
                let new_preset = mat_edit
                    .preset
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("woven_plain");
                let patch_doc = serde_json::json!({
                    "version": 1,
                    "materials": {
                        format!("m_edit_{eid}"): {
                            "preset": new_preset,
                            "params": {
                                "base_color": new_color
                            }
                        }
                    },
                    "bindings": [
                        { "select": { "part": eid }, "material": format!("m_edit_{eid}") }
                    ]
                });
                let mut patch_sys = material::lang::MaterialSystem::new();
                let registry = material::PresetRegistry::builtin();
                if material::lang::eval_material_doc(
                    &mut patch_sys,
                    &registry,
                    &patch_doc.to_string(),
                )
                .is_ok()
                {
                    if let Ok(Some((mut maps, toon_ov))) =
                        crate::engine::forma_texture_painter::bake_part_with_material_system(
                            eid,
                            scene.entities.get(eid).and_then(|e| e.rig_group.as_deref()),
                            &poly,
                            [new_color[0], new_color[1], new_color[2], 1.0],
                            &patch_sys,
                            &registry,
                        )
                    {
                        if req.rebake_material {
                            // Remap linear ORM G (roughness) & B (metallic) around explicit slider overrides
                            // while preserving procedural micro-variation and AO (R).
                            let px_count = maps.orm.pixels.len() / 4;
                            if px_count > 0
                                && (mat_edit.roughness.is_some() || mat_edit.metallic.is_some())
                            {
                                let (mut sum_g, mut sum_b) = (0.0f32, 0.0f32);
                                for px in maps.orm.pixels.chunks_exact(4) {
                                    sum_g += px[1] as f32 / 255.0;
                                    sum_b += px[2] as f32 / 255.0;
                                }
                                let mean_g = sum_g / (px_count as f32);
                                let mean_b = sum_b / (px_count as f32);
                                for px in maps.orm.pixels.chunks_exact_mut(4) {
                                    if let Some(target_r) = mat_edit.roughness {
                                        let cur_g = px[1] as f32 / 255.0;
                                        let next_g = ((cur_g - mean_g) * 0.35
                                            + target_r.clamp(0.04, 1.0))
                                        .clamp(0.04, 1.0);
                                        px[1] = (next_g * 255.0).round() as u8;
                                    }
                                    if let Some(target_m) = mat_edit.metallic {
                                        let cur_b = px[2] as f32 / 255.0;
                                        let next_b = ((cur_b - mean_b) * 0.25
                                            + target_m.clamp(0.0, 1.0))
                                        .clamp(0.0, 1.0);
                                        px[2] = (next_b * 255.0).round() as u8;
                                    }
                                }
                            }
                            direct_material_override = Some((eid.clone(), maps, toon_ov));
                        }
                    }
                } else {
                    need_rebake = req.rebake_material;
                }
                geom_changed = true;
            }

            if geom_changed {
                let _ = scene.update_part_geometry(eid, poly)?;
                // Resync XPBD soft-body & Studio ClothBindingSpec when a cloth entity's geometry changes!
                let transform_edited =
                    req.translate.is_some() || req.rotate_deg.is_some() || req.scale.is_some();
                if transform_edited {
                    if let Some(parent_bone) =
                        scene.cloth_bindings.get(eid).map(|c| c.parent_bone.clone())
                    {
                        let _ = scene.attach_cloth_entity(eid, &parent_bone, 0.20)?;
                    }
                }
            }
        }

        if let Some((eid, maps, toon_ov)) = direct_material_override {
            scene.set_part_baked_material(&eid, maps, toon_ov);
        }

        if let Some(ref stack) = req.modifier_stack {
            let eid = req
                .entity_id
                .as_deref()
                .ok_or_else(|| "[CHECK] modifierStack edit requires entityId".to_string())?;
            scene.set_entity_modifier_stack(eid, stack.clone())?;
        }

        let mut skip_post_rebake = false;
        if let Some(ref brush) = req.brush {
            let eid = req
                .entity_id
                .as_deref()
                .ok_or_else(|| "[CHECK] brush edit requires entityId".to_string())?;
            skip_post_rebake = brush.mode.trim().eq_ignore_ascii_case("texture_paint");
            let opts = scene_core::unified_scene::ViewportSculptOptions {
                falloff: parse_sculpt_falloff(brush.falloff.as_deref())?,
                cavity_automask: brush.cavity_automask.unwrap_or(0.0),
                cavity_invert: brush.cavity_invert.unwrap_or(false),
                dyntopo_max_edge: brush.dyntopo_max_edge,
                dir: brush.dir.unwrap_or([0.0, 0.0, 0.0]),
            };
            scene.apply_viewport_brush_ex(
                eid,
                &brush.mode,
                brush.hit_point,
                brush.radius.unwrap_or(0.12),
                brush.strength.unwrap_or(0.45),
                brush.color,
                brush.sculpt_kind.as_deref(),
                brush.bone_name.as_deref(),
                opts,
            )?;
        }

        if let Some(ref rl) = req.retopo_landmarks {
            let eid = req
                .entity_id
                .as_deref()
                .ok_or_else(|| "[CHECK] retopoLandmarks edit requires entityId".to_string())?;
            let _ = scene.retopologize_entity_with_landmarks(
                eid,
                &rl.curves,
                rl.max_angle_deg.unwrap_or(45.0),
                rl.retopo.unwrap_or(false),
            )?;
        }

        if let Some(ref ex) = req.extract_face_set {
            let eid = req
                .entity_id
                .as_deref()
                .ok_or_else(|| "[CHECK] extractFaceSet edit requires entityId".to_string())?;
            let _ = scene.extract_entity_face_set_as_part(eid, &ex.target_entity_id, &ex.set_ids)?;
        }

        if let Some(ref fx) = req.stroke_fx {
            match fx {
                UnifiedStrokeFxInput::AnimeStroke {
                    entity_id,
                    points,
                    radial_sides,
                    color,
                    emissive,
                } => {
                    let spec = geometry::stroke_fx::AnimeStrokeSpec {
                        points: points.clone(),
                        radial_sides: radial_sides.unwrap_or(4),
                        color: color.unwrap_or([1.0, 0.96, 0.85, 1.0]),
                        emissive: emissive.unwrap_or([0.45, 0.42, 0.35]),
                    };
                    scene.add_stroke_fx_part(entity_id, &spec)?;
                }
                UnifiedStrokeFxInput::SlashArc {
                    entity_id,
                    origin,
                    radius,
                    start_deg,
                    end_deg,
                    max_width,
                    segments,
                    color,
                } => {
                    scene.add_slash_arc_fx_part(
                        entity_id,
                        *origin,
                        *radius,
                        *start_deg,
                        *end_deg,
                        *max_width,
                        segments.unwrap_or(18),
                        color.unwrap_or([1.0, 0.96, 0.85, 1.0]),
                    )?;
                }
            }
        }

        if need_rebake && !skip_post_rebake {
            let _ = scene.bake_materials()?;
        }

        if let Some(ref rms_track) = req.lipsync_rms_track {
            let bias = req.lipsync_smile_bias.unwrap_or(scene.lipsync_smile_bias);
            scene.set_lipsync_rms_track(rms_track.clone(), bias);
        }
        if let Some(ref visemes) = req.viseme_track {
            scene.set_viseme_track(visemes.clone());
        }
        if let Some(ref fx) = req.lookdev_fx {
            let mut merged = fx.clone();
            if let Some(ref lights) = req.extra_lights {
                merged.extra_lights = lights.clone();
            }
            scene.set_lookdev_settings(merged);
        } else if let Some(ref lights) = req.extra_lights {
            let mut cur = scene.npr_v3_settings.clone().unwrap_or_default();
            cur.extra_lights = lights.clone();
            scene.set_lookdev_settings(cur);
        }
        if let Some(ref seq_shots) = req.sequencer {
            scene.sequencer = Some(seq_shots.clone());
        }
        if let Some(ref comp) = req.compositor {
            scene.compositor = Some(comp.clone());
        }
        if let Some(ref dag) = req.compositor_dag {
            scene.compositor_dag = Some(dag.clone());
        }
        scene.compositor_viewport_mode = req.compositor_viewport_mode;

        let mut motion_frame_count = 0usize;
        if let Some(ref seq) = req.sequence {
            motion_frame_count = scene.apply_character_action_sequence(seq)?;
        }
        if let Some(ref kfs) = req.bone_keyframes {
            scene.set_bone_keyframes(kfs.clone());
        }
        if let Some(enable_ragdoll) = req.ragdoll_enabled {
            if enable_ragdoll {
                let _ = scene.enable_jolt_ragdoll()?;
            } else {
                scene.disable_jolt_ragdoll();
            }
        }

        let entities = summarize_entities(scene);
        let cloth_bindings: Vec<ClothBindingSpec> =
            scene.cloth_bindings.values().cloned().collect();
        let ragdoll_body_count = scene
            .jolt_ragdoll
            .as_ref()
            .map(|r| r.bone_bodies.len())
            .unwrap_or(0);
        Ok(UnifiedEditResponse {
            scene_id: req.scene_id,
            duration_sec: scene.motion_duration_s,
            entities,
            cloth_bindings,
            baked_material_count: scene.baked_materials.len(),
            motion_frame_count,
            ragdoll_enabled: scene.jolt_ragdoll.is_some(),
            ragdoll_body_count,
            bone_keyframes: scene.bone_keyframes.clone(),
            motion_phase_tags: scene.motion_phase_tags.clone(),
        })
    })
    .await;

    match result {
        Ok(Ok(resp)) => (StatusCode::OK, Json(json!({ "success": true, "data": resp }))).into_response(),
        Ok(Err(err)) => {
            let status = if err.starts_with("Unknown unified sceneId") {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::BAD_REQUEST
            };
            (status, Json(json!({ "success": false, "error": err }))).into_response()
        }
        Err(join_err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "success": false, "error": format!("Unified edit worker failed: {join_err}") })),
        )
            .into_response(),
    }
}
