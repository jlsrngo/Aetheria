//! Rig hygiene, UV unwrap, material baking, and frame evaluation.
use super::prelude::*;
use super::*;

impl UnifiedScene {
    /// Runs `lint` rig track hygiene & skin weight validation on the active `RigSystem`.
    pub fn lint_rig_hygiene(&self) -> Result<RigHygieneReport, String> {
        let rig = self
            .rig
            .as_ref()
            .ok_or_else(|| "[CHECK] lint_rig_hygiene: no RigSystem attached".to_string())?;
        Ok(rig.lint_hygiene())
    }

    /// Evaluates per-part LBS skinning quality metrics via `rigging::bind::skin_quality`
    /// (`fragility`, stretch/normal variance, ARAP membrane energy) across all bound parts.
    pub fn evaluate_skin_quality(&self) -> Result<BTreeMap<String, SkinQualityReport>, String> {
        let rig = self
            .rig
            .as_ref()
            .ok_or_else(|| "[CHECK] evaluate_skin_quality: no RigSystem attached".to_string())?;
        let cfg = SkinPoseConfig {
            n_poses: 8,
            max_angle: 0.45,
            seed: 42,
        };
        let mut reports = BTreeMap::new();
        for (part_id, binding) in &rig.bindings {
            if binding.bone_names.len() < 2 {
                continue;
            }
            if let Ok(poly) = self.session.get_poly_part(part_id) {
                if let Ok(rep) =
                    evaluate_forma_skin_quality(part_id, &poly, &rig.skeleton, binding, &cfg)
                {
                    reports.insert(part_id.clone(), rep);
                }
            }
        }
        Ok(reports)
    }

    /// Runs Hullyeah topological repair conditioning on primary structural entities (generalized by
    /// `role`/`id` for arbitrary characters, creatures, vehicles, or props — or all entities when
    /// `condition_all == true`) instead of hardcoding entity ID `"torso"`.
    pub fn condition_primary_parts_with_hullyeah(
        &mut self,
        condition_all: bool,
    ) -> Result<Vec<ConditioningProvenance>, String> {
        let target_ids: Vec<String> = if condition_all {
            self.build_order.clone()
        } else {
            let mut matched: Vec<String> = self
                .build_order
                .iter()
                .filter(|id| {
                    let id_low = id.to_ascii_lowercase();
                    let role_low = self
                        .entities
                        .get(*id)
                        .map(|e| e.role.to_ascii_lowercase())
                        .unwrap_or_default();
                    let is_primary = |s: &str| {
                        s.contains("torso")
                            || s.contains("chest")
                            || s.contains("body")
                            || s.contains("head")
                            || s.contains("pelvis")
                            || s.contains("chassis")
                            || s.contains("hull")
                    };
                    is_primary(&id_low) || is_primary(&role_low)
                })
                .cloned()
                .collect();
            if matched.is_empty() {
                // Fallback for arbitrary props/creatures: condition the largest-volume part
                if let Some(largest) = self.build_order.iter().max_by(|a, b| {
                    let vol = |id: &str| {
                        self.entities
                            .get(id)
                            .map(|e| {
                                let d = [
                                    (e.bounds.1[0] - e.bounds.0[0]).abs(),
                                    (e.bounds.1[1] - e.bounds.0[1]).abs(),
                                    (e.bounds.1[2] - e.bounds.0[2]).abs(),
                                ];
                                d[0] * d[1] * d[2]
                            })
                            .unwrap_or(0.0)
                    };
                    vol(a).total_cmp(&vol(b))
                }) {
                    matched.push(largest.clone());
                }
            }
            matched
        };

        let mut provs = Vec::with_capacity(target_ids.len());
        for id in target_ids {
            let prov = self.condition_part_with_hullyeah(
                &id,
                ConditioningOp::Repair {
                    weld_eps: 1e-4,
                    max_hole_edges: 16,
                },
            )?;
            provs.push(prov);
        }
        Ok(provs)
    }

    /// Collects clones of all effective Forma `PolyMesh` parts (including non-destructive modifiers).
    pub fn collect_poly_meshes(&self) -> Result<BTreeMap<String, PolyMesh>, String> {
        let mut meshes = BTreeMap::new();
        for id in &self.build_order {
            let poly = self.effective_poly_part(id)?;
            meshes.insert(id.clone(), (*poly).clone());
        }
        Ok(meshes)
    }

    /// Unwraps and packs missing face-corner UVs via Hullyeah (`conditioning::uv::unwrap_and_pack_uvs`
    /// near-linear MaxRects/Skyline packer), falling back to `geometry::core::uv::unwrap_lscm` on tiny/degenerate meshes.
    /// Consults [`SceneDepsgraph`] so clean entities are skipped incrementally.
    /// Returns the number of parts unwrapped.
    pub fn unwrap_missing_uvs(&mut self) -> Result<usize, String> {
        let mut unwrapped = 0usize;
        let ids = self.build_order.clone();
        for id in ids {
            let poly = self.session.get_poly_part(&id)?;
            let geom_hash = mesh_deterministic_hash(&poly);
            if !self.depsgraph.needs_uv_unwrap(&id, geom_hash) {
                self.depsgraph.record_uv_hit();
                continue;
            }
            if poly_has_uvs(&poly) {
                self.depsgraph.mark_part_uv_clean(&id, geom_hash, false);
                self.depsgraph.record_uv_hit();
                continue;
            }
            let mut cloned = (*poly).clone();
            if hullyeah_unwrap_and_pack_forma_mesh(&mut cloned, 45.0, 0.015).is_err() {
                geometry::core::uv::unwrap_lscm(&mut cloned, 45.0, 0.015)
                    .map_err(|e| format!("unified_scene uv unwrap failed on '{id}': {e}"))?;
            }
            let post_hash = mesh_deterministic_hash(&cloned);
            self.session.set_poly_part(&id, cloned)?;
            self.depsgraph.mark_part_uv_clean(&id, post_hash, true);
            self.depsgraph.record_uv_miss();
            self.datablocks.invalidate_entity_materials(&id);
            self.datablocks.invalidate_frames();
            unwrapped += 1;
        }
        Ok(unwrapped)
    }

    /// Evaluates a Rig-Lang script against all current Forma meshes in this scene.
    pub fn set_rig_script(&mut self, rig_script: &str) -> Result<RigObservation, String> {
        let meshes = self.collect_poly_meshes()?;
        let mut rig = RigSystem::new();
        let obs = eval_rig_script_with_meshes(&mut rig, rig_script, &meshes)?;
        self.rig = Some(rig);
        self.depsgraph.mark_rig_dirty();
        self.depsgraph.mark_all_rig_clean();
        self.datablocks.invalidate_frames();
        Ok(obs)
    }

    /// Compiles and bakes a `UniversalMotionDoc` JSON timeline into `motion::SimulationWorld`.
    pub fn set_motion_doc(
        &mut self,
        motion_json: &str,
        bake_duration_s: f32,
    ) -> Result<usize, String> {
        let mut world = eval_motion_json(motion_json)?;
        let dur = bake_duration_s.max(0.1);
        let frames = world.bake(dur);
        self.motion = Some(world);
        self.motion_duration_s = dur;
        // K-MOT13: carry v2 collections into the scene (action registry,
        // per-entity AnimData for entities present in this scene, markers).
        if let Ok(raw_val) = serde_json::from_str::<serde_json::Value>(motion_json) {
            if let Ok(doc) = motion::migrate_universal_motion_json(raw_val) {
                for clip in &doc.actions {
                    self.action_registry.insert(clip.id.clone(), clip.clone());
                }
                for (entity_id, stack) in &doc.nla_tracks {
                    if self.entities.contains_key(entity_id) {
                        self.anim_data.insert(
                            entity_id.clone(),
                            motion::AnimData {
                                nla: stack.clone(),
                                drivers: doc.drivers.clone(),
                                ..Default::default()
                            },
                        );
                    }
                }
                if !doc.markers.is_empty() {
                    self.timeline_markers = doc.markers.clone();
                }
            }
        }
        self.depsgraph.mark_pose_dirty();
        self.datablocks.invalidate_frames();
        Ok(frames)
    }

    /// Evaluates a Material-Lang JSON document into `material::lang::MaterialSystem`
    /// and invalidates ONLY Material Core baked datablocks (leaving Geometry, UV, Rig, and Pose clean).
    pub fn set_material_doc(&mut self, material_json: &str) -> Result<(), String> {
        let mut sys = MaterialSystem::new();
        let registry = PresetRegistry::builtin();
        eval_material_doc(&mut sys, &registry, material_json)?;
        self.material_system = Some(sys);
        self.baked_materials.clear();
        self.compiled_wgsl_materials.clear();
        self.datablocks.clear_materials();
        self.depsgraph.mark_material_dirty();
        Ok(())
    }

    /// Unwraps missing UVs incrementally and bakes Material Core textures ONLY for dirty/uncached
    /// entities via [`SceneDepsgraph`] + [`DatablockStore`], applying active `self.face_look`
    /// overrides from `StylePack::face_style` when present.
    pub fn bake_materials(&mut self) -> Result<usize, String> {
        if self.material_system.is_none() {
            return Ok(0);
        }
        self.unwrap_missing_uvs()?;
        let registry = PresetRegistry::builtin();
        let mat_rev = self.depsgraph.revisions().mat_rev;
        let style_hash = self.compute_style_bake_hash();
        let ids = self.build_order.clone();

        for id in &ids {
            let Some(ent) = self.entities.get(id).cloned() else {
                continue;
            };
            let poly = self.effective_poly_part(&ent.id)?;
            let geom_hash = mesh_deterministic_hash(&poly);
            let key = MaterialDatablockKey {
                entity_id: ent.id.clone(),
                geom_hash,
                mat_rev,
                style_hash,
            };

            if !self.depsgraph.needs_material_bake(&ent.id, geom_hash) {
                if let Some(cached) = self.datablocks.get_material(&key) {
                    self.depsgraph.record_material_hit();
                    if !self.baked_materials.contains_key(&ent.id) {
                        self.baked_materials
                            .insert(ent.id.clone(), (cached.maps.clone(), cached.toon_override));
                    }
                    continue;
                }
            }

            let Some(ref mat_sys) = self.material_system else {
                break;
            };
            let face_look = self.face_look.as_ref();
            let base_rgba = poly
                .faces
                .first()
                .and_then(|f| poly.materials.get(f.mat_id as usize))
                .map(|m| m.color)
                .unwrap_or([0.8, 0.8, 0.8, 1.0]);
            self.depsgraph.record_material_miss();
            match crate::material_painter::compile_part_wgsl_with_material_system(
                &ent.id,
                ent.rig_group.as_deref(),
                &poly,
                base_rgba,
                mat_sys,
                &registry,
                face_look,
            ) {
                Ok(Some(wgsl)) => {
                    self.compiled_wgsl_materials.insert(ent.id.clone(), wgsl);
                }
                Ok(None) => {
                    self.compiled_wgsl_materials.remove(&ent.id);
                }
                Err(e) => {
                    self.compiled_wgsl_materials.remove(&ent.id);
                    eprintln!("[CHECK] material WGSL fallback for '{}': {e}", ent.id);
                }
            }
            if let Some((maps, toon_override)) = bake_part_with_material_system_ext(
                &ent.id,
                ent.rig_group.as_deref(),
                &poly,
                base_rgba,
                mat_sys,
                &registry,
                face_look,
            )? {
                self.datablocks.insert_material(
                    key,
                    Arc::new(BakedMaterialDatablock {
                        maps: maps.clone(),
                        toon_override,
                    }),
                );
                self.baked_materials
                    .insert(ent.id.clone(), (maps, toon_override));
            } else {
                self.baked_materials.remove(&ent.id);
            }
            self.depsgraph.mark_part_material_clean(&ent.id, geom_hash);
        }

        self.baked_materials
            .retain(|k, _| self.entities.contains_key(k));
        self.compiled_wgsl_materials
            .retain(|k, _| self.entities.contains_key(k));
        Ok(self.baked_materials.len())
    }

    /// Evaluates Motion at `time_s`, applies bone transforms to a transient copy of `RigSystem`,
    /// runs single-pass `rig.evaluate()`, and builds DQS-deformed `MeshData` for every bound part,
    /// returning a shared `Arc<EvaluatedSceneFrame>` cached in [`DatablockStore`].
    pub fn evaluate_at_shared(&self, time_s: f32) -> Result<Arc<EvaluatedSceneFrame>, String> {
        let clamped_t = time_s.max(0.0);
        let frame_key = EvaluatedFrameKey {
            pose_rev: self.depsgraph.revisions().pose_rev,
            time_us: (clamped_t * 1_000_000.0).round() as i64,
            state_hash: self.compute_frame_state_hash(),
        };
        if let Some(cached) = self.datablocks.get_frame(&frame_key) {
            self.depsgraph.record_pose_hit();
            return Ok(cached);
        }
        self.depsgraph.record_pose_miss();
        let frame = self.evaluate_at_uncached(time_s)?;
        let shared = Arc::new(frame);
        self.datablocks.insert_frame(frame_key, Arc::clone(&shared));
        Ok(shared)
    }

    /// Evaluates Motion at `time_s`, returning an owned [`EvaluatedSceneFrame`] backed by the
    /// incremental [`DatablockStore`] cache.
    pub fn evaluate_at(&self, time_s: f32) -> Result<EvaluatedSceneFrame, String> {
        self.evaluate_at_shared(time_s).map(|arc| (*arc).clone())
    }

    /// K-GP-A3: registers (or replaces) a Grease Pencil datablock by
    /// name and returns its registry key. Marks the pose revision dirty
    /// so cached frames are not served stale.
    pub fn register_grease_pencil(
        &mut self,
        datablock: crate::grease_pencil::GreasePencilDatablock,
    ) -> String {
        let name = datablock.name.clone();
        self.grease_pencil_datablocks
            .insert(name.clone(), datablock);
        self.depsgraph.mark_pose_dirty();
        name
    }

    /// K-GP-A3: looks up a registered Grease Pencil datablock by name.
    pub fn grease_pencil_datablock(
        &self,
        name: &str,
    ) -> Option<&crate::grease_pencil::GreasePencilDatablock> {
        self.grease_pencil_datablocks.get(name)
    }

    /// K-GP-A3: removes a registered Grease Pencil datablock.
    pub fn remove_grease_pencil(&mut self, name: &str) -> bool {
        let removed = self.grease_pencil_datablocks.remove(name).is_some();
        if removed {
            self.depsgraph.mark_pose_dirty();
        }
        removed
    }

    /// K-GP-A3: evaluated Grease Pencil strokes at GP `frame` across
    /// all registered datablocks (datablock name order, then layer
    /// order): keyframe interpolation first, then curve-type sampling
    /// at resolution 4 per segment. Hidden layers contribute only as
    /// mask sources (K-GP6, flagged `layer_visible = false`).
    pub fn evaluate_grease_pencil_at_frame(
        &self,
        frame: i32,
    ) -> Vec<EvaluatedGpStroke> {
        self.evaluate_grease_pencil_at_frame_with_poses(
            frame,
            &std::collections::BTreeMap::new(),
        )
    }

    /// K-GP15: as `evaluate_grease_pencil_at_frame`, additionally
    /// applying multi-bone armature deformation (when the datablock
    /// binds an armature entity) and bone layer parenting from the
    /// evaluated bone poses.
    pub fn evaluate_grease_pencil_at_frame_with_poses(
        &self,
        frame: i32,
        poses: &BTreeMap<String, BoneWorldPose>,
    ) -> Vec<EvaluatedGpStroke> {
        self.evaluate_grease_pencil_at_frame_f64_with_poses(frame as f64, poses)
    }

    pub fn evaluate_grease_pencil_at_frame_f64_with_poses(
        &self,
        frame_f64: f64,
        poses: &BTreeMap<String, BoneWorldPose>,
    ) -> Vec<EvaluatedGpStroke> {
        self.evaluate_grease_pencil_at_frame_f64_with_poses_and_params(
            frame_f64,
            poses,
            &BTreeMap::new(),
        )
    }

    fn evaluate_grease_pencil_at_frame_f64_with_poses_and_params(
        &self,
        frame_f64: f64,
        poses: &BTreeMap<String, BoneWorldPose>,
        gp_parameters: &BTreeMap<String, f64>,
    ) -> Vec<EvaluatedGpStroke> {
        self.evaluate_grease_pencil_at_frame_f64_with_poses_and_params_ex(
            frame_f64,
            poses,
            gp_parameters,
            true,
        )
    }

    fn evaluate_grease_pencil_at_frame_f64_with_poses_and_params_ex(
        &self,
        frame_f64: f64,
        poses: &BTreeMap<String, BoneWorldPose>,
        gp_parameters: &BTreeMap<String, f64>,
        apply_stroke_shader_fx: bool,
    ) -> Vec<EvaluatedGpStroke> {
        self.evaluate_grease_pencil_at_frame_f64_with_poses_and_params_cam(
            frame_f64,
            poses,
            gp_parameters,
            apply_stroke_shader_fx,
            None,
        )
    }

    fn evaluate_grease_pencil_at_frame_f64_with_poses_and_params_cam(
        &self,
        frame_f64: f64,
        poses: &BTreeMap<String, BoneWorldPose>,
        gp_parameters: &BTreeMap<String, f64>,
        apply_stroke_shader_fx: bool,
        camera_eye_yup: Option<Vec3>,
    ) -> Vec<EvaluatedGpStroke> {
        let frame = frame_f64.round() as i32;
        let mut out = Vec::new();
        if self.grease_pencil_datablocks.is_empty() {
            return out;
        }
        let params = geometry::grease_pencil::GpInterpolateParams::default();
        // K-GP15: skin matrices (glam pose -> rigging Transform) once.
        let bone_order: Vec<String> = poses.keys().cloned().collect();
        let skin_mats: BTreeMap<String, rigging::core::Transform> = poses
            .iter()
            .map(|(name, pose)| {
                let (s, r, t) = pose.skin_mat.to_scale_rotation_translation();
                (
                    name.clone(),
                    rigging::core::Transform {
                        pos: rigging::core::Vec3::new(t.x as f64, t.y as f64, t.z as f64),
                        rot: rigging::core::Quat::from_xyzw(
                            r.x as f64, r.y as f64, r.z as f64, r.w as f64,
                        ),
                        scale: rigging::core::Vec3::new(s.x as f64, s.y as f64, s.z as f64),
                    },
                )
            })
            .collect();
        for (name, datablock) in &self.grease_pencil_datablocks {
            // D3: local bone-name table extended by weight-channel writes.
            let mut bone_names_local = datablock.bone_names.clone();
            let mut shrinkwrap_cache: std::collections::HashMap<
                String,
                Option<std::sync::Arc<geometry::core::PolyMesh>>,
            > = std::collections::HashMap::new();
            let mod_override =
                apply_gp_modifier_param_overrides(name, &datablock.modifier_stack, gp_parameters);
            let db_stack = mod_override.as_ref().unwrap_or(&datablock.modifier_stack);
            // K-GP6: layers referenced as masks (and whether any mask
            // hides its source layer from the final composite).
            let mut mask_referenced: std::collections::HashSet<&str> =
                std::collections::HashSet::new();
            let mut hidden_by_mask: std::collections::HashSet<&str> =
                std::collections::HashSet::new();
            for layer in &datablock.layers {
                for mask in &layer.masks {
                    mask_referenced.insert(mask.layer_name.as_str());
                    if mask.hide {
                        hidden_by_mask.insert(mask.layer_name.as_str());
                    }
                }
            }
            for (layer_index, layer) in datablock.layers.iter().enumerate() {
                let (eff_vis, group_opacity) =
                    datablock.effective_layer_visibility_and_opacity(layer_index);
                let is_mask_source = mask_referenced.contains(layer.name.as_str());
                if !eff_vis && !is_mask_source {
                    continue;
                }
                let visible =
                    eff_vis && !hidden_by_mask.contains(layer.name.as_str());
                let needs_drawing_resolve = !datablock.drawings.is_empty()
                    && layer.frames.values().any(|f| f.drawing_id.is_some());
                // Bypass the hide check for mask-source evaluation (and resolve drawing_id if used).
                let mut cloned_owner;
                let layer_ref = if !eff_vis || needs_drawing_resolve {
                    cloned_owner = layer.clone();
                    if !eff_vis {
                        cloned_owner.hide = false;
                    }
                    if needs_drawing_resolve {
                        for fr in cloned_owner.frames.values_mut() {
                            if fr.drawing_id.is_some() {
                                fr.strokes = fr.resolved_strokes(&datablock.drawings).to_vec();
                            }
                        }
                    }
                    &cloned_owner
                } else {
                    layer
                };
                let pass_override =
                    filter_modifier_stack_for_layer_pass(db_stack, layer_ref.pass_index);
                let active_stack = pass_override.as_ref().unwrap_or(db_stack);
                // K-GP24: layer properties (translation/rotation/scale/
                // opacity) evaluated at the fractional GP frame.
                // D1: TimeOffset stack entries shift the sampling frame.
                let sample_frame = active_stack.mapped_frame(frame);
                let sample_frame_f64 = sample_frame as f64 + (frame_f64 - frame as f64);
                let mut layer_props = layer_props_at_f64(layer_ref, sample_frame_f64);
                layer_props.opacity *= group_opacity;
                // K-GP24: layer material override wins over the
                // stroke `material_index` lookup.
                let layer_material = layer_ref.material.clone();
                // K-GP6: first mask wins on legacy EvaluatedGpStroke fields.
                let (mask_datablock, mask_layer, mask_invert) = match layer_ref.masks.first() {
                    Some(m) => (
                        Some(name.clone()),
                        Some(m.layer_name.clone()),
                        m.invert,
                    ),
                    None => (None, None, false),
                };
                for stroke in layer_ref.strokes_at_interpolated_f64(sample_frame_f64, &params) {
                    let mut evaluated = stroke.clone();
                    evaluated.points =
                        stroke.evaluated_points_smooth(stroke.curve_resolution.unwrap_or(4) as usize);
                    let has_inline_armature = active_stack.modifiers.iter().any(|e| {
                        matches!(e.modifier, crate::grease_pencil::GpModifier::Armature { .. })
                            && e.influence.passes(&evaluated, &layer_ref.name, &bone_names_local)
                    });
                    // D1/M2: modifier stack (inline Armature + layer.pass_index).
                    let mut pieces = active_stack.apply_with_poses(
                        &evaluated,
                        sample_frame,
                        &layer_ref.name,
                        &mut bone_names_local,
                        &skin_mats,
                        &bone_order,
                    );
                    // G34/37: evaluate arbitrary Geometry Nodes modifier entries over GP strokes.
                    for entry in &active_stack.modifiers {
                        let crate::grease_pencil::GpModifier::GeometryNodes {
                            graph_name,
                            inline_graph,
                        } = &entry.modifier
                        else {
                            continue;
                        };
                        if !entry.influence.enabled || entry.influence.influence <= 0.0 {
                            continue;
                        }
                        let resolved_graph = inline_graph.as_ref().or_else(|| {
                            self.geo_node_graphs
                                .get(graph_name)
                                .or_else(|| self.geo_node_graphs.get(name))
                                .and_then(|v| v.first())
                        });
                        if let Some(graph) = resolved_graph {
                            let scene_time_s =
                                sample_frame_f64 / (crate::grease_pencil::GP_DEFAULT_FPS as f64);
                            let mut next_pieces = Vec::with_capacity(pieces.len());
                            for p in pieces {
                                if !entry.influence.passes_with_pass(
                                    &p,
                                    &layer_ref.name,
                                    layer_ref.pass_index,
                                    &bone_names_local,
                                ) {
                                    next_pieces.push(p);
                                    continue;
                                }
                                match crate::grease_pencil::gp_evaluate_geometry_nodes(
                                    std::slice::from_ref(&p),
                                    &layer_ref.name,
                                    p.depth_order_3d,
                                    graph,
                                    &BTreeMap::new(),
                                    scene_time_s,
                                ) {
                                    Ok(gn_out) => {
                                        for (idx_gn, mut s_out) in gn_out.into_iter().enumerate() {
                                            if idx_gn == 0 && entry.influence.influence < 0.9999 {
                                                s_out = crate::grease_pencil::gp_blend_stroke_pair_public(
                                                    &p,
                                                    &s_out,
                                                    entry.influence.influence,
                                                );
                                            }
                                            next_pieces.push(s_out);
                                        }
                                    }
                                    Err(_) => next_pieces.push(p),
                                }
                            }
                            pieces = next_pieces;
                        }
                    }
                    let fx_override = apply_gp_shader_fx_param_overrides(
                        name,
                        &datablock.shader_fx,
                        gp_parameters,
                    );
                    let active_fx = fx_override.as_ref().unwrap_or(&datablock.shader_fx);
                    // D7: shader FX (stroke-space fallback for CPU/export; skipped on GPU where image-space GP_FX_WGSL runs).
                    let pieces: Vec<_> = if apply_stroke_shader_fx {
                        pieces
                            .into_iter()
                            .flat_map(|p| {
                                crate::grease_pencil::gp_apply_shader_fx(
                                    vec![p],
                                    active_fx,
                                )
                            })
                            .collect()
                    } else {
                        pieces
                    };
                    for piece in pieces {
                    let mut evaluated = piece;
                    // D3: shrinkwrap entries resolve against scene meshes.
                    for entry in &active_stack.modifiers {
                        let crate::grease_pencil::GpModifier::Shrinkwrap {
                            target_entity,
                            mode,
                            offset,
                        } = &entry.modifier
                        else {
                            continue;
                        };
                        if !entry.influence.passes_with_pass(
                            &evaluated,
                            &layer_ref.name,
                            layer_ref.pass_index,
                            &bone_names_local,
                        ) {
                            continue;
                        }
                        let mesh = shrinkwrap_cache
                            .entry(target_entity.clone())
                            .or_insert_with(|| {
                                self.effective_poly_part(target_entity).ok()
                            })
                            .clone();
                        if let Some(mesh) = mesh {
                            let wrapped = crate::grease_pencil::gp_shrinkwrap_with_offset(
                                &evaluated, &mesh, *mode, *offset,
                            );
                            evaluated = crate::grease_pencil::gp_blend_stroke_pair_public(
                                &evaluated,
                                &wrapped,
                                entry.influence.influence,
                            );
                        }
                    }
                    // K-GP15: multi-bone armature deform (when not handled inline by
                    // `GpModifier::Armature`), then layer parenting.
                    if datablock.armature_entity.is_some()
                        && !poses.is_empty()
                        && !has_inline_armature
                    {
                        evaluated = crate::grease_pencil::gp_armature_stroke_multibone(
                            &evaluated,
                            &bone_names_local,
                            &skin_mats,
                            &bone_order,
                        );
                    }
                    if let Some(bone) = &layer_ref.parent_bone {
                        if let Some(pose) = poses.get(bone) {
                            let m = pose.skin_mat
                                * glam::Mat4::from_cols_array(&layer_ref.parent_inv);
                            for p in &mut evaluated.points {
                                p.co =
                                    m.transform_point3(glam::Vec3::from_array(p.co)).to_array();
                                if let Some(h) = p.handle_left {
                                    p.handle_left =
                                        Some(m.transform_point3(glam::Vec3::from_array(h)).to_array());
                                }
                                if let Some(h) = p.handle_right {
                                    p.handle_right =
                                        Some(m.transform_point3(glam::Vec3::from_array(h)).to_array());
                                }
                            }
                        }
                    }
                    let material = if let Some(m) = &layer_material {
                        Some(m.clone())
                    } else {
                        datablock.materials.get(evaluated.material_index).cloned()
                    };
                    out.push(EvaluatedGpStroke {
                        datablock: name.clone(),
                        layer_index,
                        stroke: evaluated,
                        props: layer_props,
                        material,
                        blend_mode: layer_ref.blend_mode,
                        mask_datablock: mask_datablock.clone(),
                        mask_layer: mask_layer.clone(),
                        mask_invert,
                        layer_visible: visible,
                        onion_fade: None,
                        onion_before: false,
                        alpha_scale: 1.0,
                    });
                    }
                }
                // D1/M2: evaluate LineArt modifiers targeting this visible layer.
                if visible {
                    let eye_zup = camera_eye_yup
                        .map(|e| [e.x, -e.z, e.y])
                        .unwrap_or([0.0, -3.5, 0.0]);
                    for entry in &active_stack.modifiers {
                        let crate::grease_pencil::GpModifier::LineArt { params: la_params } =
                            &entry.modifier
                        else {
                            continue;
                        };
                        if !entry.influence.enabled || entry.influence.influence <= 0.0 {
                            continue;
                        }
                        if let Some(ref want_layer) = entry.influence.layer_name {
                            if (want_layer != &layer_ref.name) != entry.influence.invert_layer {
                                continue;
                            }
                        }
                        let targets: Vec<String> = match &la_params.target_entity {
                            Some(id) => vec![id.clone()],
                            None => self.build_order.clone(),
                        };
                        let mut tpl = crate::grease_pencil::GpStroke::default();
                        let mut tp = crate::grease_pencil::GpPoint::new(0.0, 0.0, 0.0);
                        tp.radius = la_params.radius * 0.5;
                        tp.color = [0.0; 4];
                        tpl.points.push(tp);
                        for target_id in targets {
                            let mesh = shrinkwrap_cache
                                .entry(target_id.clone())
                                .or_insert_with(|| self.effective_poly_part(&target_id).ok())
                                .clone();
                            let Some(mesh) = mesh else {
                                continue;
                            };
                            let eye_v = glam::Vec3::from_array(eye_zup);
                            for mut s in crate::grease_pencil::gp_lineart_strokes(
                                &mesh,
                                eye_zup,
                                la_params,
                                &tpl,
                            ) {
                                for p in &mut s.points {
                                    p.radius = la_params.radius * 0.5;
                                    p.color = [0.0; 4];
                                    let pv = glam::Vec3::from_array(p.co);
                                    let to_eye = (eye_v - pv).normalize_or_zero();
                                    p.co = (pv + to_eye * 0.05).to_array();
                                }
                                out.push(EvaluatedGpStroke {
                                    datablock: name.clone(),
                                    layer_index,
                                    stroke: s,
                                    props: layer_props,
                                    material: layer_material
                                        .clone()
                                        .or_else(|| datablock.materials.first().cloned()),
                                    blend_mode: layer_ref.blend_mode,
                                    mask_datablock: mask_datablock.clone(),
                                    mask_layer: mask_layer.clone(),
                                    mask_invert,
                                    layer_visible: visible,
                                    onion_fade: None,
                                    onion_before: false,
                                    alpha_scale: 1.0,
                                });
                            }
                        }
                    }
                }
            }
        }
        out
    }

    /// K-GP17: onion ghost strokes around `frame` from datablocks with
    /// onion skinning enabled. Respects per-layer `use_onion_skinning`,
    /// evaluates each ghost frame using `sample_poses_at_time`, and
    /// applies `keyframe_type_filter` across all `GpOnionMode` modes.
    pub fn evaluate_onion_skin_at_frame(
        &self,
        frame: i32,
        poses: &BTreeMap<String, BoneWorldPose>,
    ) -> Vec<EvaluatedGpStroke> {
        use crate::grease_pencil::GpOnionMode;
        let mut ghost_frames: Vec<i32> = Vec::new();
        let mut fade_by_db_frame: std::collections::BTreeMap<(String, i32), (f32, bool)> =
            std::collections::BTreeMap::new();
        for datablock in self.grease_pencil_datablocks.values() {
            let o = &datablock.onion;
            if !o.enabled || !datablock.layers.iter().any(|l| l.use_onion_skinning) {
                continue;
            }
            let layer_matches_filter = |f: i32| -> bool {
                match o.keyframe_type_filter {
                    None => true,
                    Some(kf) => datablock.layers.iter().any(|l| {
                        l.use_onion_skinning
                            && l.frames.get(&f).is_some_and(|fr| fr.frame_type == kf)
                    }),
                }
            };
            let frames: Vec<(i32, bool)> = match o.mode {
                GpOnionMode::Absolute => {
                    let step = o.frame_step.max(1);
                    (1..=o.num_before.max(0))
                        .map(|i| (frame - i * step, true))
                        .chain((1..=o.num_after.max(0)).map(|i| (frame + i * step, false)))
                        .filter(|(f, _)| layer_matches_filter(*f))
                        .collect()
                }
                GpOnionMode::Relative => {
                    let mut keys: Vec<i32> = datablock
                        .layers
                        .iter()
                        .filter(|l| l.use_onion_skinning)
                        .flat_map(|l| {
                            l.frames
                                .iter()
                                .filter(|(_, fr)| {
                                    o.keyframe_type_filter
                                        .is_none_or(|kf| fr.frame_type == kf)
                                })
                                .map(|(k, _)| *k)
                        })
                        .collect();
                    keys.sort_unstable();
                    keys.dedup();
                    let before: Vec<i32> = keys
                        .iter()
                        .copied()
                        .filter(|f| *f < frame)
                        .rev()
                        .take(o.num_before.max(0) as usize)
                        .collect();
                    let after: Vec<i32> = keys
                        .iter()
                        .copied()
                        .filter(|f| *f > frame)
                        .take(o.num_after.max(0) as usize)
                        .collect();
                    before
                        .into_iter()
                        .map(|f| (f, true))
                        .chain(after.into_iter().map(|f| (f, false)))
                        .collect()
                }
                GpOnionMode::Selected => {
                    let mut seen = std::collections::HashSet::new();
                    o.selected_frames
                        .iter()
                        .copied()
                        .filter(|f| *f != frame && seen.insert(*f) && layer_matches_filter(*f))
                        .map(|f| (f, f < frame))
                        .collect()
                }
            };
            // Fade ranks by step within each side (nearest = rank 0).
            let mut before_rank = 0usize;
            let mut after_rank = 0usize;
            for (f, before) in frames {
                let rank = if before {
                    let r = before_rank;
                    before_rank += 1;
                    r
                } else {
                    let r = after_rank;
                    after_rank += 1;
                    r
                };
                let fade = if o.use_fade {
                    0.5f32.powi(rank as i32 + 1)
                } else {
                    1.0
                };
                fade_by_db_frame.insert((datablock.name.clone(), f), (fade, before));
                if !ghost_frames.contains(&f) {
                    ghost_frames.push(f);
                }
            }
        }
        let mut out = Vec::new();
        for f in ghost_frames {
            let ghost_poses_owned;
            let ghost_poses = if self.rig.is_some() {
                ghost_poses_owned =
                    self.sample_poses_at_time(f as f32 / crate::grease_pencil::GP_DEFAULT_FPS);
                &ghost_poses_owned
            } else {
                poses
            };
            for mut evaluated in self.evaluate_grease_pencil_at_frame_with_poses(f, ghost_poses) {
                let Some(&(fade, before)) = fade_by_db_frame.get(&(evaluated.datablock.clone(), f))
                else {
                    continue;
                };
                if !evaluated.layer_visible {
                    continue;
                }
                let Some(datablock) = self.grease_pencil_datablocks.get(&evaluated.datablock) else {
                    continue;
                };
                let Some(layer) = datablock.layers.get(evaluated.layer_index) else {
                    continue;
                };
                if !layer.use_onion_skinning {
                    continue;
                }
                if let Some(kf) = datablock.onion.keyframe_type_filter {
                    if !layer.frames.get(&f).is_some_and(|fr| fr.frame_type == kf) {
                        continue;
                    }
                }
                evaluated.onion_fade = Some(fade);
                evaluated.onion_before = before;
                out.push(evaluated);
            }
        }
        out
    }

    /// Samples rig bone poses at `time_s` (`SimulationWorld` + bone keyframe
    /// overrides + `anim_data` bone rotation offsets) without evaluating meshes.
    pub(crate) fn sample_poses_at_time(&self, time_s: f32) -> BTreeMap<String, BoneWorldPose> {
        let Some(mut working_rig) = self.rig.clone() else {
            return BTreeMap::new();
        };
        let t = time_s.max(0.0);
        if let Some(ref world) = self.motion {
            if let Some(snap) = world.sample_interpolated(t) {
                let pose_map = SimulationWorld::snapshot_to_pose_map(&snap);
                working_rig.apply_bone_poses(&pose_map);
            }
        }
        let kf_overrides = self.sample_bone_keyframe_overrides(t);
        for (bname, (pos_off, rot_q)) in kf_overrides {
            if let Some(b) = working_rig.skeleton.bones.get_mut(&bname) {
                b.local_pos += pos_off;
                b.local_rot = (b.local_rot * rot_q).normalize();
            }
        }
        if !self.anim_data.is_empty() {
            let mut ctx = motion::SceneEvalContext {
                time_s: t as f64,
                ..Default::default()
            };
            for (name, bone) in &working_rig.skeleton.bones {
                ctx.bone_rotations.insert(name.clone(), bone.local_rot);
                ctx.bone_channels.insert(
                    motion::SceneEvalContext::bone_channel_key(name, "loc_x"),
                    bone.local_pos.x as f64,
                );
                ctx.bone_channels.insert(
                    motion::SceneEvalContext::bone_channel_key(name, "loc_y"),
                    bone.local_pos.y as f64,
                );
                ctx.bone_channels.insert(
                    motion::SceneEvalContext::bone_channel_key(name, "loc_z"),
                    bone.local_pos.z as f64,
                );
            }
            if let Ok(poses) = working_rig.evaluate() {
                for (name, pose) in &poses {
                    ctx.points.insert(name.clone(), pose.world_head);
                }
            }
            for anim in self.anim_data.values() {
                if let Ok(out) = motion::evaluate_anim_data(anim, &self.action_registry, &ctx, t) {
                    for (bone_name, q) in &out.pose.bone_rot_offsets {
                        if let Some(b) = working_rig.skeleton.bones.get_mut(bone_name) {
                            b.local_rot = (b.local_rot * *q).normalize();
                        }
                    }
                }
            }
        }
        working_rig.evaluate().unwrap_or_default()
    }

    /// K-GP24: registers a GP parameter override by path (e.g.
    /// `modifier:...`, `fx:...`) with an F-Curve keyframe set.
    pub fn set_gp_parameter(
        &mut self,
        path: &str,
        keyframes: Vec<motion::ScalarKeyframe>,
    ) {
        self.gp_parameter_overrides
            .insert(path.to_string(), (keyframes, motion::FcurveSpec::default()));
    }

    /// K-GP24: resolves all registered GP parameter overrides at
    /// `time_s` via the Motion scalar keyframe evaluator.
    fn evaluate_gp_parameters(&self, time_s: f32) -> BTreeMap<String, f64> {
        let mut out = BTreeMap::new();
        for (path, (keys, spec)) in &self.gp_parameter_overrides {
            let value = motion::interpolate_keyframes_scalar_ex(
                keys,
                time_s.max(0.0),
                0.0,
                spec,
            ) as f64;
            out.insert(path.clone(), value);
        }
        out
    }

    pub(crate) fn evaluate_at_uncached(&self, time_s: f32) -> Result<EvaluatedSceneFrame, String> {
        self.evaluate_at_uncached_ex_cam(time_s, true, None)
    }

    pub(crate) fn evaluate_at_uncached_ex_cam(
        &self,
        time_s: f32,
        apply_gp_stroke_shader_fx: bool,
        camera_eye_yup: Option<Vec3>,
    ) -> Result<EvaluatedSceneFrame, String> {
        let mut motion_applied_bones = Vec::new();
        let mut working_rig = self.rig.clone();

        if let (Some(ref world), Some(ref mut rig)) = (&self.motion, &mut working_rig) {
            if let Some(snap) = world.sample_interpolated(time_s.max(0.0)) {
                let pose_map = SimulationWorld::snapshot_to_pose_map(&snap);
                motion_applied_bones = rig.apply_bone_poses(&pose_map);
            }
        }

        // Apply editable per-bone keyframe overrides (`MVC §2.7`) smoothly on top of SimulationWorld.
        if let Some(ref mut rig) = working_rig {
            let kf_overrides = self.sample_bone_keyframe_overrides(time_s.max(0.0));
            for (bname, (pos_off, rot_q)) in kf_overrides {
                if let Some(b) = rig.skeleton.bones.get_mut(&bname) {
                    b.local_pos += pos_off;
                    b.local_rot = (b.local_rot * rot_q).normalize();
                    if !motion_applied_bones.iter().any(|x| x == &bname) {
                        motion_applied_bones.push(bname);
                    }
                }
            }
        }

        // K-MOT2/K-MOT9/K-MOT11/K-MOT12: per-entity AnimData (slotted action +
        // NLA stack + tweak + overrides) evaluated through `core/motion` on top
        // of the layers above; drivers write material params and shapekey
        // weights; `physics_kinematic_blend` channels blend the ragdoll below.
        let mut driver_material: BTreeMap<(String, String), f64> = BTreeMap::new();
        let mut driver_shapekeys: BTreeMap<String, f64> = BTreeMap::new();
        let mut camera_params: BTreeMap<String, f64> = BTreeMap::new();
        let mut light_params: BTreeMap<String, f64> = BTreeMap::new();
        for (key, (keys, spec)) in &self.camera_fcurves {
            let v = motion::interpolate_keyframes_scalar_ex(keys, time_s.max(0.0), 0.0, spec);
            camera_params.insert(format!("camera:{key}"), v as f64);
        }
        let mut physics_blend = 0.0f32;
        if !self.anim_data.is_empty() {
            let mut ctx = motion::SceneEvalContext {
                time_s: time_s.max(0.0) as f64,
                ..Default::default()
            };
            if let Some(ref rig) = working_rig {
                for (name, bone) in &rig.skeleton.bones {
                    ctx.bone_rotations.insert(name.clone(), bone.local_rot);
                    ctx.bone_channels
                        .insert(motion::SceneEvalContext::bone_channel_key(name, "loc_x"), bone.local_pos.x as f64);
                    ctx.bone_channels
                        .insert(motion::SceneEvalContext::bone_channel_key(name, "loc_y"), bone.local_pos.y as f64);
                    ctx.bone_channels
                        .insert(motion::SceneEvalContext::bone_channel_key(name, "loc_z"), bone.local_pos.z as f64);
                }
                if let Ok(poses) = rig.evaluate() {
                    for (name, pose) in &poses {
                        ctx.points.insert(name.clone(), pose.world_head);
                    }
                }
            }
            for (entity_id, anim) in &self.anim_data {
                let out = motion::evaluate_anim_data(anim, &self.action_registry, &ctx, time_s.max(0.0))?;
                if let Some(v) = out.pose.channels.get("physics_kinematic_blend") {
                    physics_blend = physics_blend.max(v.clamp(0.0, 1.0));
                }
                if let Some(ref mut rig) = working_rig {
                    for (bone_name, q) in &out.pose.bone_rot_offsets {
                        if let Some(b) = rig.skeleton.bones.get_mut(bone_name) {
                            b.local_rot = (b.local_rot * *q).normalize();
                            if !motion_applied_bones.iter().any(|x| x == bone_name) {
                                motion_applied_bones.push(bone_name.clone());
                            }
                        }
                    }
                }
                for (target, value) in &out.drivers {
                    if let Some(rest) = target.strip_prefix("mat:") {
                        if let Some((ent, param)) = rest.split_once('/') {
                            driver_material.insert((ent.to_string(), param.to_string()), *value);
                        }
                    } else if let Some(name) = target.strip_prefix("shapekey:") {
                        driver_shapekeys.insert(name.to_string(), *value);
                    } else if target.starts_with("camera:") {
                        camera_params.insert(target.clone(), *value);
                    } else if target.starts_with("light:") {
                        light_params.insert(target.clone(), *value);
                    }
                }
                let _ = entity_id;
            }
        }

        // Consume authoritative JoltPhysics outputs (ragdoll + ground/character controller)
        // directly into the transient working rig so evaluated poses & rendered meshes reflect physics.
        if let Some(ref mut rig) = working_rig {
            let ragdoll_active =
                if let (Some(ref ragdoll), Some(ref jw)) = (&self.jolt_ragdoll, &self.jolt_world) {
                    let rag_poses = ragdoll.to_pose_map(jw);
                    // Convert Y-up Jolt deltas -> Forma Z-up (`+X -> +X`, `+Y -> +Z`, `+Z -> -Y`)
                    let c_y2z = glam::Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
                    let c_inv = c_y2z.inverse();
                    let root_delta_yup = rag_poses
                        .get("pelvis")
                        .or_else(|| rag_poses.get("root"))
                        .map(|(dp, _)| *dp)
                        .unwrap_or(Vec3::ZERO);
                    let root_delta_zup =
                        Vec3::new(root_delta_yup.x, -root_delta_yup.z, root_delta_yup.y);
                    let root_name = if rig.skeleton.bones.contains_key("root") {
                        Some("root".to_string())
                    } else {
                        rig.skeleton
                            .bones
                            .iter()
                            .find(|(_, b)| b.parent.is_none())
                            .map(|(k, _)| k.clone())
                    };
                    if let Some(rname) = root_name {
                        if let Some(rb) = rig.skeleton.bones.get_mut(&rname) {
                            rb.local_pos += root_delta_zup;
                        }
                    }
                    // K-MOT12: capture the kinematic (Action/NLA) pose so the
                    // `physics_kinematic_blend` channel can slerp between it
                    // (0) and the full ragdoll pose (1) instead of popping.
                    let pre_ragdoll_rots: BTreeMap<String, glam::Quat> = rig
                        .skeleton
                        .bones
                        .iter()
                        .map(|(k, b)| (k.clone(), b.local_rot))
                        .collect();
                    for (bone_name, (_pos_yup, rot_yup)) in rag_poses {
                        if let Some(b) = rig.skeleton.bones.get_mut(&bone_name) {
                            let rest_q = self
                                .jolt_ragdoll_rest_rots
                                .get(&bone_name)
                                .copied()
                                .unwrap_or(glam::Quat::IDENTITY);
                            let delta_yup = (rot_yup * rest_q.inverse()).normalize();
                            let delta_zup = (c_y2z * delta_yup * c_inv).normalize();
                            b.local_rot = delta_zup;
                        }
                    }
                    if physics_blend < 1.0 - 1e-6 {
                        for (bone_name, bone) in rig.skeleton.bones.iter_mut() {
                            if let Some(pre_q) = pre_ragdoll_rots.get(bone_name) {
                                bone.local_rot =
                                    motion::slerp_shortest_path(*pre_q, bone.local_rot, physics_blend);
                            }
                        }
                    }
                    true
                } else {
                    false
                };
            if !ragdoll_active {
                if let Some(ref ch) = self.jolt_character {
                    let prelim_poses = rig.evaluate()?;
                    // Lowest foot/bone point in Forma Z-up space
                    let mut lowest_z = f32::INFINITY;
                    for (bname, wp) in &prelim_poses {
                        if bname.starts_with("foot") || bname.starts_with("shin") {
                            lowest_z = lowest_z.min(wp.world_head.z).min(wp.world_tail.z);
                        }
                    }
                    if !lowest_z.is_finite() {
                        for wp in prelim_poses.values() {
                            lowest_z = lowest_z.min(wp.world_head.z).min(wp.world_tail.z);
                        }
                    }
                    let root_name = if rig.skeleton.bones.contains_key("root") {
                        Some("root".to_string())
                    } else {
                        rig.skeleton
                            .bones
                            .iter()
                            .find(|(_, b)| b.parent.is_none())
                            .map(|(k, _)| k.clone())
                    };
                    if let Some(rname) = root_name {
                        if let Some(root_bone) = rig.skeleton.bones.get_mut(&rname) {
                            // Authoritative Jolt ground plane height & horizontal displacement -> Forma Z-up.
                            // Always enforce anti-penetration / elevated floor lift (`dz > 0`); only pull
                            // downward (`dz < 0`) when the Jolt floor itself is lowered below rest and landed,
                            // so normal swing/jump foot lift above y=0 is never snapped down.
                            let target_foot_z = ch.foot_y();
                            let jolt_dx = ch.position.x - self.jolt_origin_xz[0];
                            let jolt_dy = -(ch.position.z - self.jolt_origin_xz[1]);
                            if lowest_z.is_finite() {
                                let dz = target_foot_z - lowest_z;
                                if let Some(gy) = self.jolt_ground_y {
                                    if dz > 1e-4 {
                                        root_bone.local_pos.z += dz;
                                    } else if dz < -1e-4
                                        && gy < -1e-3
                                        && ch.ground_state == GroundState::OnGround
                                    {
                                        root_bone.local_pos.z += dz;
                                    }
                                }
                            }
                            if jolt_dx.abs() > 1e-4 || jolt_dy.abs() > 1e-4 {
                                root_bone.local_pos.x += jolt_dx;
                                root_bone.local_pos.y += jolt_dy;
                            }
                        }
                    }
                }
            }
        }

        if let Some(ref mut rig) = working_rig {
            let bone_rots: BTreeMap<String, glam::Quat> = rig
                .skeleton
                .bones
                .iter()
                .map(|(k, b)| (k.clone(), b.local_rot))
                .collect();
            let rms_opt = self.sample_lipsync_rms(time_s.max(0.0));
            let viseme_opt = self
                .sample_viseme_at(time_s.max(0.0))
                .map(|(p, w)| (p.to_string(), w));
            for bank in rig.shape_keys.values_mut() {
                bank.evaluate_timeline(time_s.max(0.0));
                bank.evaluate_pose_drivers(&bone_rots);
                if let Some((ref ph, w)) = viseme_opt {
                    bank.apply_viseme_weights(ph, w, 0.0, 0.0);
                } else if let Some(rms) = rms_opt {
                    bank.apply_lipsync_rms(rms, self.lipsync_smile_bias);
                }
                // K-MOT9: scene drivers targeting shapekeys write last.
                for (name, v) in &driver_shapekeys {
                    bank.set_weight(name, *v as f32);
                }
            }
        }

        let poses = if let Some(ref mut rig) = working_rig {
            let (p, driven_banks) = rig.evaluate_with_shape_keys()?;
            for (part_name, dbank) in driven_banks {
                rig.shape_keys.insert(part_name, dbank);
            }
            for bank in rig.shape_keys.values_mut() {
                for (name, v) in &driver_shapekeys {
                    bank.set_weight(name, *v as f32);
                }
            }
            p
        } else {
            BTreeMap::new()
        };

        let mut parts = BTreeMap::new();
        // K-REN22: active view layer primary-visibility filtering (v1
        // semantics: excluded entities produce no part this frame).
        let active_layer = self.active_view_layer_spec().cloned();
        if active_layer.as_ref().is_some_and(|l| !l.use_for_rendering) {
            let evaluated_speakers = self.evaluate_audio_speakers_at(time_s, &parts);
            return Ok(EvaluatedSceneFrame {
                time_s,
                poses,
                motion_applied_bones,
                parts,
                camera_params,
                light_params,
                // K-GP-A3: non-rendered view layer suppresses GP too.
                gp_strokes: Vec::new(),
                gp_parameters: BTreeMap::new(),
                soft_body_positions: BTreeMap::new(),
                particles: BTreeMap::new(),
                hair_strands: BTreeMap::new(),
                volume_grids: BTreeMap::new(),
                evaluated_speakers,
            });
        }
        for id in &self.build_order {
            let Some(ent) = self.entities.get(id) else {
                continue;
            };
            if active_layer.as_ref().is_some_and(|l| l.excludes_entity(&ent.id)) {
                continue;
            }
            let poly = self.effective_poly_part_at(&ent.id, time_s)?;
            let active_bank = working_rig
                .as_ref()
                .and_then(|r| r.shape_keys.get(&ent.forma_part))
                .filter(|b| {
                    b.pin.is_some()
                        || b.targets
                            .values()
                            .any(|t| !t.mute && t.clamped_weight().abs() > 1e-6)
                });
            let part_masks = working_rig
                .as_ref()
                .and_then(|r| r.part_vertex_masks.get(&ent.forma_part));
            let morphed_poly_opt: Option<PolyMesh> = active_bank.map(|bank| {
                let mut cloned = (*poly).clone();
                let mut pos_buf: Vec<[f32; 3]> = cloned
                    .verts
                    .iter()
                    .map(|v| [v.x as f32, v.y as f32, v.z as f32])
                    .collect();
                bank.apply_in_place_masked(&mut pos_buf, part_masks);
                for (v, np) in cloned.verts.iter_mut().zip(pos_buf.into_iter()) {
                    v.x = np[0] as f64;
                    v.y = np[1] as f64;
                    v.z = np[2] as f64;
                }
                cloned
            });
            // K-SIM15: Geometry Nodes stack applied over the (morphed) base.
            let geonode_poly_opt: Option<PolyMesh> =
                if self.geo_node_graphs.contains_key(&ent.id) {
                    Some(
                        self.evaluate_geo_node_stack(
                            &ent.id,
                            morphed_poly_opt.as_ref().unwrap_or(poly.as_ref()),
                            time_s,
                        )?,
                    )
                } else {
                    None
                };
            let eval_poly: &PolyMesh = geonode_poly_opt
                .as_ref()
                .or_else(|| morphed_poly_opt.as_ref())
                .unwrap_or(poly.as_ref());

            let (mut base_color, mut metallic, mut roughness, mut emissive) = eval_poly
                .faces
                .first()
                .and_then(|f| eval_poly.materials.get(f.mat_id as usize))
                .or_else(|| eval_poly.materials.first())
                .map(|m| (m.color, m.metallic, m.roughness, m.emissive))
                .unwrap_or(([0.78, 0.78, 0.80, 1.0], 0.05, 0.55, [0.0; 3]));
            // K-WF2 / K-REN22: active ViewLayer `material_override` replaces per-part lookdev colors cleanly.
            if let Some(ov_mat) = active_layer
                .as_ref()
                .and_then(|l| l.material_override.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let mut found = None;
                for other in self.entities.values() {
                    if let Ok(op) = self.effective_poly_part(&other.id) {
                        if let Some(m) = op.materials.iter().find(|m| m.name == ov_mat) {
                            found = Some((m.color, m.metallic, m.roughness, m.emissive));
                            break;
                        }
                    }
                }
                let (bc, mt, rg, em) = found.unwrap_or(([0.72, 0.72, 0.72, 1.0], 0.0, 0.55, [0.0; 3]));
                base_color = bc;
                metallic = mt;
                roughness = rg;
                emissive = em;
            }
            if !self.material_keyframes.is_empty() || !self.material_fcurves.is_empty() {
                if let Some(m) = self.sample_material_param(&ent.id, "metallic", time_s) {
                    metallic = m.clamp(0.0, 1.0);
                }
                if let Some(r) = self.sample_material_param(&ent.id, "roughness", time_s) {
                    roughness = r.clamp(0.04, 1.0);
                }
                if let Some(em) = self.sample_material_param(&ent.id, "emissive", time_s) {
                    let s = em.max(0.0);
                    emissive = [base_color[0] * s, base_color[1] * s, base_color[2] * s];
                }
                if let Some(r) = self.sample_material_param(&ent.id, "base_r", time_s) {
                    base_color[0] = r.clamp(0.0, 1.0);
                }
                if let Some(g) = self.sample_material_param(&ent.id, "base_g", time_s) {
                    base_color[1] = g.clamp(0.0, 1.0);
                }
                if let Some(b) = self.sample_material_param(&ent.id, "base_b", time_s) {
                    base_color[2] = b.clamp(0.0, 1.0);
                }
            }
            // K-MOT9: driver outputs (`mat:{entity}/{param}`) win over keyframes.
            if let Some(&v) = driver_material.get(&(ent.id.clone(), "metallic".into())) {
                metallic = (v as f32).clamp(0.0, 1.0);
            }
            if let Some(&v) = driver_material.get(&(ent.id.clone(), "roughness".into())) {
                roughness = (v as f32).clamp(0.04, 1.0);
            }
            if let Some(&v) = driver_material.get(&(ent.id.clone(), "emissive".into())) {
                let s = (v as f32).max(0.0);
                emissive = [base_color[0] * s, base_color[1] * s, base_color[2] * s];
            }
            if let Some(&v) = driver_material.get(&(ent.id.clone(), "base_r".into())) {
                base_color[0] = (v as f32).clamp(0.0, 1.0);
            }
            if let Some(&v) = driver_material.get(&(ent.id.clone(), "base_g".into())) {
                base_color[1] = (v as f32).clamp(0.0, 1.0);
            }
            if let Some(&v) = driver_material.get(&(ent.id.clone(), "base_b".into())) {
                base_color[2] = (v as f32).clamp(0.0, 1.0);
            }
            // K-MAT17: every bound shader param (any name) resolved this
            // frame — F-Curves/keyframes first, `mat:` drivers win.
            let mut shader_params = self.sample_shader_params(&ent.id, time_s);
            for ((e, p), v) in driver_material.iter() {
                if e == &ent.id {
                    shader_params.insert(p.clone(), *v as f32);
                }
            }

            // K-SIM2: apply active SoftBody deformation when not overridden by active cloth (`MOT-02`).
            let softbody_poly_opt: Option<PolyMesh> = if !self.active_cloths.contains_key(&ent.id) {
                self.soft_bodies
                    .get(&ent.id)
                    .or_else(|| self.motion.as_ref().and_then(|w| w.soft_bodies.get(&ent.id)))
                    .filter(|sb| sb.positions.len() == eval_poly.verts.len())
                    .map(|sb| {
                        let mut deformed = (*eval_poly).clone();
                        for (i, p) in sb.positions.iter().enumerate() {
                            deformed.verts[i] = geometry::core::math::Vec3::new(
                                p.x as f64,
                                p.y as f64,
                                p.z as f64,
                            );
                        }
                        deformed
                    })
            } else {
                None
            };
            let eval_poly_sim: &PolyMesh = softbody_poly_opt.as_ref().unwrap_or(eval_poly);

            let mut mesh_data = if let Some(sb) = self.active_cloths.get(&ent.id) {
                // K-SIM20: baked point cache wins for deterministic scrubbing.
                let cached = self.sample_cloth_cache(&ent.id, time_s).and_then(|positions| {
                    (positions.len() == sb.positions.len()).then_some({
                        let mut c = sb.clone();
                        c.positions = positions;
                        c
                    })
                });
                let simulated = cached.as_ref().unwrap_or(sb).to_forma_mesh(eval_poly_sim);
                poly_mesh_to_mesh_data(&simulated)
            } else if let Some(ref rig) = working_rig {
                if rig.bindings.contains_key(&ent.forma_part) {
                    crate::bridges::rig_core_bridge::build_skinned_mesh_data_for_rig_part(
                        eval_poly_sim,
                        rig,
                        &poses,
                        &ent.forma_part,
                    )?
                } else if morphed_poly_opt.is_some() || softbody_poly_opt.is_some() {
                    poly_mesh_to_mesh_data(eval_poly_sim)
                } else {
                    let geom_hash = mesh_deterministic_hash(eval_poly_sim);
                    let (cached_mesh, hit) =
                        self.datablocks
                            .get_or_build_rest_mesh(&ent.id, geom_hash, || {
                                poly_mesh_to_mesh_data(eval_poly_sim)
                            });
                    if hit {
                        self.depsgraph.record_mesh_view_hit();
                    } else {
                        self.depsgraph.record_mesh_view_miss();
                    }
                    (*cached_mesh).clone()
                }
            } else if morphed_poly_opt.is_some() || softbody_poly_opt.is_some() {
                poly_mesh_to_mesh_data(eval_poly_sim)
            } else {
                let geom_hash = mesh_deterministic_hash(eval_poly_sim);
                let (cached_mesh, hit) =
                    self.datablocks
                        .get_or_build_rest_mesh(&ent.id, geom_hash, || {
                            poly_mesh_to_mesh_data(eval_poly_sim)
                        });
                if hit {
                    self.depsgraph.record_mesh_view_hit();
                } else {
                    self.depsgraph.record_mesh_view_miss();
                }
                (*cached_mesh).clone()
            };

            // PARBONE (kernel parity K-RIG1): rigid follower entities ride
            // their bone's rest→pose skinning delta (keep-transform binding).
            if let Some(bone_id) = &ent.parent_bone {
                if let Some(pose) = poses.get(bone_id) {
                    apply_parbone_transform(&mut mesh_data, pose);
                }
            }

            // K-SIM8: rigid-body delta transform (Active/Kinematic comps).
            if let Some(comp) = self.rigid_bodies.get(&ent.id).cloned() {
                if matches!(
                    comp.kind,
                    crate::unified_scene::types::RigidBodyKind::Active
                        | crate::unified_scene::types::RigidBodyKind::Kinematic
                ) {
                    if let Some(world) = &self.jolt_world {
                        let body_pose = world
                            .snapshot_at_time(time_s)
                            .and_then(|snap| snap.bodies.get(&comp.body_id))
                            .map(|bs| (bs.position, bs.rotation))
                            .or_else(|| world.bodies.get(&comp.body_id).map(|b| (b.position, b.rotation)));
                        if let Some((b_pos, b_rot)) = body_pose {
                            let drot = (b_rot * comp.init_rotation.inverse()).normalize();
                            let dpos = b_pos - comp.init_position;
                            if dpos.length_squared() > 1e-12 || drot.angle_between(glam::Quat::IDENTITY) > 1e-9 {
                                for v in mesh_data.vertices.iter_mut() {
                                    let rel = glam::Vec3::from_array(v.pos) - comp.init_position;
                                    let np = comp.init_position + drot * rel + dpos;
                                    v.pos = np.to_array();
                                    v.normal = (drot * glam::Vec3::from_array(v.normal).normalize_or_zero()).to_array();
                                    v.smooth_normal = (drot * glam::Vec3::from_array(v.smooth_normal).normalize_or_zero()).to_array();
                                    let t = glam::Vec3::from_array([v.tangent[0], v.tangent[1], v.tangent[2]]);
                                    let nt = drot * t;
                                    v.tangent = [nt.x, nt.y, nt.z, v.tangent[3]];
                                }
                            }
                        }
                    }
                }
            }

            parts.insert(
                ent.id.clone(),
                EvaluatedPartGeometry {
                    entity_id: ent.id.clone(),
                    mesh_data,
                    base_color,
                    metallic,
                    roughness,
                    emissive,
                    shader_params,
                },
            );
        }

        // K-GP24: resolved GP parameter overrides at this scene time
        // (resolved before GP evaluation so `modifier/<idx>/<field>` applies inline).
        let gp_parameters = self.evaluate_gp_parameters(time_s);

        // K-GP-A3: Grease Pencil strokes at this scene time
        // using true sub-frame `f64` (`time_s * GP_DEFAULT_FPS`).
        let gp_frame_f64 =
            (time_s.max(0.0) as f64) * (crate::grease_pencil::GP_DEFAULT_FPS as f64);
        let gp_frame = gp_frame_f64.round() as i32;
        let mut gp_strokes = self.evaluate_grease_pencil_at_frame_f64_with_poses_and_params_cam(
            gp_frame_f64,
            &poses,
            &gp_parameters,
            apply_gp_stroke_shader_fx,
            camera_eye_yup,
        );
        // K-GP25 render: GP motion blur by shutter accumulation. When
        // any datablock enables it, the whole GP evaluation is sampled
        // over the shutter window with sub-frame bone poses and
        // alpha-weighted equally.
        let mb_active = self
            .grease_pencil_datablocks
            .values()
            .any(|d| d.motion_blur.enabled && d.motion_blur.steps > 1);
        if mb_active {
            let settings: Vec<_> = self
                .grease_pencil_datablocks
                .values()
                .filter(|d| d.motion_blur.enabled && d.motion_blur.steps > 1)
                .map(|d| (d.name.clone(), d.motion_blur.shutter_frames.max(0.0), d.motion_blur.steps.max(2)))
                .collect();
            let mut sampled: Vec<EvaluatedGpStroke> = Vec::new();
            for (db_name, shutter, steps) in &settings {
                let weight = 1.0 / (*steps).max(1) as f32;
                for k in 0..*steps {
                    let frac = if *steps > 1 {
                        k as f64 / (*steps - 1) as f64 - 0.5
                    } else {
                        0.0
                    };
                    let f = gp_frame_f64 + frac * (*shutter as f64);
                    let sub_time_s = (f as f32) / crate::grease_pencil::GP_DEFAULT_FPS;
                    let sub_poses_owned;
                    let sub_poses = if (sub_time_s - time_s.max(0.0)).abs() <= 1e-6 {
                        &poses
                    } else {
                        sub_poses_owned = self.sample_poses_at_time(sub_time_s);
                        &sub_poses_owned
                    };
                    for mut s in self.evaluate_grease_pencil_at_frame_f64_with_poses_and_params_ex(
                        f,
                        sub_poses,
                        &gp_parameters,
                        apply_gp_stroke_shader_fx,
                    ) {
                        if s.datablock == *db_name {
                            s.alpha_scale *= weight;
                            sampled.push(s);
                        }
                    }
                }
            }
            // Non-MB datablocks keep full weight.
            gp_strokes.retain(|s| {
                !self
                    .grease_pencil_datablocks
                    .get(&s.datablock)
                    .is_some_and(|d| d.motion_blur.enabled && d.motion_blur.steps > 1)
            });
            gp_strokes.extend(sampled);
        }
        // K-GP17: onion ghosts only in preview mode (never in exports).
        if self.gp_onion_preview {
            gp_strokes.extend(self.evaluate_onion_skin_at_frame(gp_frame, &poses));
        }

        // K-GP24: post-evaluation GP parameter overrides (`gp:<db>/...`,
        // `gp:<db>/<layer>/...`, `gp:<db>/layer/<layer>/...`, and
        // `gp:<db>/material/<mat>/<field>`).
        if !gp_parameters.is_empty() {
            let apply_scalar_field = |ev: &mut EvaluatedGpStroke, field: &str, v: f32| match field {
                "opacity" => ev.props.opacity = v.clamp(0.0, 1.0),
                "thickness" => {
                    let s = v.max(0.0);
                    for p in &mut ev.stroke.points {
                        p.pressure = (p.pressure * s).max(0.0);
                        if p.radius > 0.0 {
                            p.radius = (p.radius * s).max(0.0);
                        }
                    }
                }
                "offset_x" => ev.props.translation[0] += v,
                "offset_y" => ev.props.translation[1] += v,
                "offset_z" => ev.props.translation[2] += v,
                "rotation_deg" => ev.props.rotation_deg = v,
                "scale_x" => ev.props.scale[0] = v,
                "scale_y" => ev.props.scale[1] = v,
                "scale_z" => ev.props.scale[2] = v,
                _ => {}
            };
            let apply_material_field = |ev: &mut EvaluatedGpStroke, field: &str, v: f32| {
                let c = v.clamp(0.0, 1.0);
                match field {
                    "color_r" => {
                        for p in &mut ev.stroke.points {
                            p.color[0] = c;
                        }
                    }
                    "color_g" => {
                        for p in &mut ev.stroke.points {
                            p.color[1] = c;
                        }
                    }
                    "color_b" => {
                        for p in &mut ev.stroke.points {
                            p.color[2] = c;
                        }
                    }
                    "color_a" => {
                        for p in &mut ev.stroke.points {
                            p.color[3] = c;
                        }
                    }
                    "fill_color_r" => ev.stroke.fill_color[0] = c,
                    "fill_color_g" => ev.stroke.fill_color[1] = c,
                    "fill_color_b" => ev.stroke.fill_color[2] = c,
                    "fill_color_a" => ev.stroke.fill_color[3] = c,
                    "fill_opacity" => ev.stroke.fill_opacity = c,
                    _ => {}
                }
            };
            for ev in &mut gp_strokes {
                let layer_name = self
                    .grease_pencil_datablocks
                    .get(&ev.datablock)
                    .and_then(|d| d.layers.get(ev.layer_index))
                    .map(|l| l.name.as_str())
                    .unwrap_or("");
                let db_prefix = format!("gp:{}/", ev.datablock);
                let layer_prefix = format!("gp:{}/{}/", ev.datablock, layer_name);
                let explicit_layer_prefix = format!("gp:{}/layer/{}/", ev.datablock, layer_name);
                let mat_prefix = format!("gp:{}/material/", ev.datablock);
                // Pass 1: datablock-wide scalar fields (`gp:<db>/<field>`).
                for (path, val) in &gp_parameters {
                    if let Some(key) = path.strip_prefix(&db_prefix) {
                        if !key.contains('/') {
                            apply_scalar_field(ev, key, *val as f32);
                        }
                    }
                }
                // Pass 2: layer-specific overrides (`gp:<db>/<layer>/<field>` and `gp:<db>/layer/<layer>/<field>`).
                for (path, val) in &gp_parameters {
                    let key = path
                        .strip_prefix(&layer_prefix)
                        .or_else(|| path.strip_prefix(&explicit_layer_prefix));
                    if let Some(k) = key {
                        if !k.contains('/') {
                            apply_scalar_field(ev, k, *val as f32);
                        }
                    }
                }
                // Pass 3: material overrides (`gp:<db>/material/<mat>/<field>`).
                for (path, val) in &gp_parameters {
                    if let Some(rest) = path.strip_prefix(&mat_prefix) {
                        if let Some((mat_name, field)) = rest.split_once('/') {
                            if ev.material.as_deref() == Some(mat_name) {
                                apply_material_field(ev, field, *val as f32);
                            }
                        }
                    }
                }
            }
        }

        // K-SIM2/4/7/10: sample all active simulation subsystems into EvaluatedSceneFrame (`MOT-02`).
        let mut soft_body_positions: BTreeMap<String, Vec<[f32; 3]>> = BTreeMap::new();
        for (id, sb) in &self.soft_bodies {
            soft_body_positions.insert(id.clone(), sb.positions.iter().map(|p| p.to_array()).collect());
        }
        let mut particles: BTreeMap<String, Vec<motion::Particle3dSample>> = BTreeMap::new();
        for (id, ps) in &self.particle_sims {
            particles.insert(id.clone(), ps.samples());
        }
        let mut hair_strands: BTreeMap<String, Vec<Vec<[f32; 3]>>> = BTreeMap::new();
        for (id, hs) in &self.hair_systems {
            hair_strands.insert(
                id.clone(),
                hs.strands
                    .iter()
                    .map(|s| s.points.iter().map(|p| p.to_array()).collect())
                    .collect(),
            );
        }
        let mut volume_grids: BTreeMap<String, render_cpu::cpu::volume::VolumeGridBox> = BTreeMap::new();
        for (id, vg) in &self.volume_sims {
            volume_grids.insert(id.clone(), Self::volume_grid_to_box(vg));
        }
        if let Some(ref world) = self.motion {
            for (id, sb) in &world.soft_bodies {
                soft_body_positions
                    .entry(id.clone())
                    .or_insert_with(|| sb.positions.iter().map(|p| p.to_array()).collect());
            }
            for (id, ps) in &world.particle_sims {
                particles.entry(id.clone()).or_insert_with(|| ps.samples());
            }
            for (id, hs) in &world.hair_systems {
                hair_strands.entry(id.clone()).or_insert_with(|| {
                    hs.strands
                        .iter()
                        .map(|s| s.points.iter().map(|p| p.to_array()).collect())
                        .collect()
                });
            }
            for (id, vg) in &world.volume_sims {
                volume_grids
                    .entry(id.clone())
                    .or_insert_with(|| Self::volume_grid_to_box(vg));
            }
        }

        let evaluated_speakers = self.evaluate_audio_speakers_at(time_s, &parts);

        Ok(EvaluatedSceneFrame {
            time_s,
            poses,
            motion_applied_bones,
            parts,
            camera_params,
            light_params,
            gp_strokes,
            gp_parameters,
            soft_body_positions,
            particles,
            hair_strands,
            volume_grids,
            evaluated_speakers,
        })
    }

    fn evaluate_audio_speakers_at(
        &self,
        time_s: f32,
        parts: &BTreeMap<String, EvaluatedPartGeometry>,
    ) -> Vec<crate::sequencer::audio_mix::EvaluatedSceneSpeaker> {
        let dt = 1.0 / 60.0f32;
        self.audio_speakers
            .iter()
            .map(|spk| {
                let entity_centroid = spk
                    .attach_entity
                    .as_ref()
                    .and_then(|eid| parts.get(eid))
                    .and_then(|part| {
                        let verts = &part.mesh_data.vertices;
                        if verts.is_empty() {
                            None
                        } else {
                            let inv = 1.0 / verts.len() as f32;
                            let mut sum = [0.0f32; 3];
                            for v in verts {
                                sum[0] += v.pos[0];
                                sum[1] += v.pos[1];
                                sum[2] += v.pos[2];
                            }
                            Some([sum[0] * inv, sum[1] * inv, sum[2] * inv])
                        }
                    });
                let world_position = entity_centroid.unwrap_or_else(|| spk.position_at(time_s));
                let velocity = spk.velocity_at(time_s, dt);
                crate::sequencer::audio_mix::EvaluatedSceneSpeaker {
                    id: spk.id.clone(),
                    active: spk.is_active_at(time_s),
                    world_position,
                    velocity,
                    forward: spk.forward_at(time_s),
                    volume: spk.volume,
                    pitch: spk.pitch,
                }
            })
            .collect()
    }
}

/// Linearly interpolates `GpLayerProps` at a fractional GP frame (`f64`).
fn layer_props_at_f64(
    layer: &crate::grease_pencil::GpLayer,
    frame_f64: f64,
) -> crate::grease_pencil::GpLayerProps {
    if layer.frames.is_empty() {
        return crate::grease_pencil::GpLayerProps {
            opacity: layer.opacity,
            ..Default::default()
        };
    }
    let nearest_i = frame_f64.round() as i32;
    if (frame_f64 - nearest_i as f64).abs() < 1e-6 {
        if let Some(exact) = layer.frames.get(&nearest_i) {
            return exact.props;
        }
    }
    let floor_i = frame_f64.floor() as i32;
    let prev = layer.frames.range(..=floor_i).next_back();
    let next = layer.frames.range((floor_i + 1)..).next();
    match (prev, next) {
        (Some((&pf, pf_frame)), Some((&nf, nf_frame))) => {
            let span = (nf - pf) as f64;
            let t = if span > 1e-12 {
                ((frame_f64 - pf as f64) / span).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let tf = t as f32;
            let lerp = |a: f32, b: f32| a + (b - a) * tf;
            crate::grease_pencil::GpLayerProps {
                translation: [
                    lerp(pf_frame.props.translation[0], nf_frame.props.translation[0]),
                    lerp(pf_frame.props.translation[1], nf_frame.props.translation[1]),
                    lerp(pf_frame.props.translation[2], nf_frame.props.translation[2]),
                ],
                rotation_deg: lerp(pf_frame.props.rotation_deg, nf_frame.props.rotation_deg),
                scale: [
                    lerp(pf_frame.props.scale[0], nf_frame.props.scale[0]),
                    lerp(pf_frame.props.scale[1], nf_frame.props.scale[1]),
                    lerp(pf_frame.props.scale[2], nf_frame.props.scale[2]),
                ],
                opacity: lerp(pf_frame.props.opacity, nf_frame.props.opacity),
            }
        }
        (Some((_, pf_frame)), None) => pf_frame.props,
        (None, Some((_, nf_frame))) => nf_frame.props,
        (None, None) => crate::grease_pencil::GpLayerProps::default(),
    }
}

/// Applies `gp:<db>/modifier/<idx>/<field>` overrides to a transient modifier stack clone.
fn apply_gp_modifier_param_overrides(
    db_name: &str,
    stack: &crate::grease_pencil::GpModifierStack,
    gp_parameters: &BTreeMap<String, f64>,
) -> Option<crate::grease_pencil::GpModifierStack> {
    if gp_parameters.is_empty() || stack.modifiers.is_empty() {
        return None;
    }
    let mod_prefix = format!("gp:{db_name}/modifier/");
    let mut cloned: Option<crate::grease_pencil::GpModifierStack> = None;
    for (path, val) in gp_parameters {
        let Some(rest) = path.strip_prefix(&mod_prefix) else {
            continue;
        };
        let Some((idx_str, field)) = rest.split_once('/') else {
            continue;
        };
        let Ok(idx) = idx_str.parse::<usize>() else {
            continue;
        };
        if idx >= stack.modifiers.len() {
            continue;
        }
        let st = cloned.get_or_insert_with(|| stack.clone());
        let entry = &mut st.modifiers[idx];
        let v = *val as f32;
        use crate::grease_pencil::GpModifier;
        match (&mut entry.modifier, field) {
            (GpModifier::Thickness { factor, .. }, "factor" | "thickness") => *factor = v,
            (GpModifier::Opacity { factor, .. }, "factor" | "opacity") => *factor = v,
            (GpModifier::Multiply { factor, .. }, "factor") => *factor = v,
            (GpModifier::Color { factor, .. }, "factor") => *factor = v,
            (GpModifier::Outline { thickness, .. }, "thickness") => *thickness = v,
            (GpModifier::Noise { strength, .. }, "strength") => *strength = v,
            (GpModifier::Noise { scale, .. }, "scale") => *scale = v,
            (GpModifier::TimeOffset { scale, .. }, "scale") => *scale = v,
            (GpModifier::Texture { scale, .. }, "scale") => *scale = v,
            (GpModifier::Simplify { tolerance, .. }, "tolerance") => *tolerance = v,
            (GpModifier::LengthTrim { max_length, .. }, "max_length") => *max_length = v,
            (GpModifier::Offset { distance, .. }, "distance") => *distance = v,
            (GpModifier::Envelope { amplitude, .. }, "amplitude") => *amplitude = v,
            (GpModifier::Subdivide { spacing, .. }, "spacing") => *spacing = v,
            (GpModifier::WeightAngle { power, .. }, "power") => *power = v,
            (GpModifier::WeightProximity { radius, .. }, "radius") => *radius = v,
            (GpModifier::Hook { falloff_radius, .. }, "falloff_radius") => *falloff_radius = v,
            (_, "influence") => entry.influence.influence = v.clamp(0.0, 1.0),
            _ => {}
        }
    }
    cloned
}

/// Applies `gp:<db>/fx/<idx>/<field>` overrides to a transient shader FX stack clone (`K-GP24`).
pub(super) fn apply_gp_shader_fx_param_overrides(
    db_name: &str,
    stack: &crate::grease_pencil::GpShaderFxStack,
    gp_parameters: &BTreeMap<String, f64>,
) -> Option<crate::grease_pencil::GpShaderFxStack> {
    if gp_parameters.is_empty() || stack.effects.is_empty() {
        return None;
    }
    let fx_prefix = format!("gp:{db_name}/fx/");
    let mut cloned: Option<crate::grease_pencil::GpShaderFxStack> = None;
    for (path, val) in gp_parameters {
        let Some(rest) = path.strip_prefix(&fx_prefix) else {
            continue;
        };
        let Some((idx_str, field)) = rest.split_once('/') else {
            continue;
        };
        let Ok(idx) = idx_str.parse::<usize>() else {
            continue;
        };
        if idx >= stack.effects.len() {
            continue;
        }
        let st = cloned.get_or_insert_with(|| stack.clone());
        let entry = &mut st.effects[idx];
        let v = *val as f32;
        use crate::grease_pencil::GpShaderFx;
        match (&mut entry.effect, field) {
            (GpShaderFx::Blur { radius }, "radius") => *radius = v.max(0.0),
            (GpShaderFx::Colorize { hue_shift_deg, .. }, "hue_shift_deg" | "hue") => *hue_shift_deg = v,
            (GpShaderFx::Colorize { saturation, .. }, "saturation") => *saturation = v.max(0.0),
            (GpShaderFx::Glow { radius, .. }, "radius") => *radius = v.max(0.0),
            (GpShaderFx::Glow { strength, .. }, "strength") => *strength = v.clamp(0.0, 1.0),
            (GpShaderFx::Pixelize { cell_size }, "cell_size" | "size") => *cell_size = v.max(1e-4),
            (GpShaderFx::Rim { strength, .. }, "strength") => *strength = v.clamp(0.0, 1.0),
            (GpShaderFx::Shadow { strength, .. }, "strength") => *strength = v.clamp(0.0, 1.0),
            (GpShaderFx::Shadow { blur_radius, .. }, "blur_radius" | "radius") => *blur_radius = v.max(0.0),
            (GpShaderFx::Swirl { angle_deg, .. }, "angle_deg" | "angle") => *angle_deg = v,
            (GpShaderFx::Swirl { radius, .. }, "radius") => *radius = v.max(0.0),
            (GpShaderFx::Wave { amplitude, .. }, "amplitude") => *amplitude = v,
            (GpShaderFx::Wave { frequency, .. }, "frequency") => *frequency = v,
            (GpShaderFx::Wave { phase, .. }, "phase") => *phase = v,
            (_, "enabled") => entry.enabled = *val >= 0.5,
            _ => {}
        }
    }
    cloned
}

/// Filters modifier entries by `layer.pass_index` so `apply_with_poses` also honors `layer_pass`.
fn filter_modifier_stack_for_layer_pass(
    stack: &crate::grease_pencil::GpModifierStack,
    layer_pass: i32,
) -> Option<crate::grease_pencil::GpModifierStack> {
    if !stack
        .modifiers
        .iter()
        .any(|e| e.influence.layer_pass.is_some())
    {
        return None;
    }
    let mut out = crate::grease_pencil::GpModifierStack::default();
    for entry in &stack.modifiers {
        let pass_ok = entry
            .influence
            .layer_pass
            .is_none_or(|wp| (layer_pass == wp) != entry.influence.invert_layer_pass);
        if pass_ok {
            let mut e = entry.clone();
            e.influence.layer_pass = None;
            e.influence.invert_layer_pass = false;
            out.modifiers.push(e);
        }
    }
    Some(out)
}

/// Applies a bone's rest→pose skinning delta to a rigid follower mesh
/// (PARBONE, kernel parity K-RIG1): positions ride the full skin matrix,
/// normals ride its linear part (renormalized).
fn apply_parbone_transform(mesh_data: &mut MeshData, pose: &BoneWorldPose) {
    let m = pose.skin_mat;
    let lin = glam::Mat3::from_cols(
        Vec3::new(m.col(0).x, m.col(0).y, m.col(0).z),
        Vec3::new(m.col(1).x, m.col(1).y, m.col(1).z),
        Vec3::new(m.col(2).x, m.col(2).y, m.col(2).z),
    );
    let rot_normal = |n: [f32; 3]| -> [f32; 3] {
        let v = lin * Vec3::from_array(n);
        if v.length_squared() > 1e-12 {
            v.normalize().to_array()
        } else {
            n
        }
    };
    for v in &mut mesh_data.vertices {
        v.pos = m.transform_point3(Vec3::from_array(v.pos)).to_array();
        v.normal = rot_normal(v.normal);
        v.smooth_normal = rot_normal(v.smooth_normal);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use render_gpu::mesh::Vertex;

    #[test]
    fn parbone_transform_moves_vertices_with_bone_delta() {
        let mut md = MeshData {
            vertices: vec![Vertex {
                pos: [1.0, 0.0, 0.0],
                normal: [1.0, 0.0, 0.0],
                smooth_normal: [1.0, 0.0, 0.0],
                uv: [0.0, 0.0],
                tangent: [0.0, 0.0, 0.0, 1.0],
            }],
            indices: Vec::new(),
        };
        let pose = BoneWorldPose {
            world_head: Vec3::ZERO,
            world_tail: Vec3::Y,
            world_rot: glam::Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2),
            skin_mat: Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2),
        };
        apply_parbone_transform(&mut md, &pose);
        let p = Vec3::from_array(md.vertices[0].pos);
        assert!((p - Vec3::new(0.0, 1.0, 0.0)).length() < 1e-6, "pos {p:?}");
        let n = Vec3::from_array(md.vertices[0].normal);
        assert!((n - Vec3::new(0.0, 1.0, 0.0)).length() < 1e-6, "normal {n:?}");
    }

    #[test]
    fn gp_subframe_f64_interpolates_layer_props_and_motion_blur_rig_poses() {
        use crate::grease_pencil::{
            GpInfluence, GpLayer, GpLayerProps, GpModifier, GpModifierEntry,
            GpMotionBlurSettings, GpPoint, GpStroke, GreasePencilDatablock, GP_DEFAULT_FPS,
        };

        let mut scene = UnifiedScene::from_forma_script(
            "gp_mb_subframe",
            Some("a = box(0.2, 0.2, 0.2)"),
        )
        .expect("scene");
        let mut rig = RigSystem::new();
        rig.skeleton
            .add_bone(rigging::RigBone::new("root", None, Vec3::ZERO, Vec3::Z))
            .unwrap();
        scene.rig = Some(rig);
        scene.set_bone_keyframes(vec![
            BoneKeyframe {
                bone: "root".to_string(),
                time_s: 0.0,
                rotation_deg: [0.0; 3],
                position_offset: Some([0.0, 0.0, 0.0]),
                ease: Some("linear".to_string()),
            },
            BoneKeyframe {
                bone: "root".to_string(),
                time_s: 2.0 / GP_DEFAULT_FPS,
                rotation_deg: [0.0; 3],
                position_offset: Some([4.0, 0.0, 0.0]),
                ease: Some("linear".to_string()),
            },
        ]);

        let mut bone_names = Vec::new();
        let p0 = GpPoint::new(0.0, 0.0, 0.0)
            .with_bone_weights(&mut bone_names, &[("root".to_string(), 1.0)]);
        let p1 = GpPoint::new(0.0, 1.0, 0.0)
            .with_bone_weights(&mut bone_names, &[("root".to_string(), 1.0)]);
        let mut ink = GpLayer::new("ink");
        ink.pass_index = 3;
        ink.add_stroke(0, GpStroke::new(vec![p0, p1]));
        ink.set_layer_props(
            0,
            GpLayerProps {
                translation: [0.0, 0.0, 0.0],
                rotation_deg: 0.0,
                scale: [1.0, 1.0, 1.0],
                opacity: 1.0,
            },
        );
        ink.add_stroke(2, GpStroke::new(vec![p0, p1]));
        ink.set_layer_props(
            2,
            GpLayerProps {
                translation: [2.0, 0.0, 0.0],
                rotation_deg: 90.0,
                scale: [3.0, 3.0, 3.0],
                opacity: 0.2,
            },
        );

        let mut db = GreasePencilDatablock::new("hero");
        db.bone_names = bone_names;
        db.modifier_stack.modifiers.push(GpModifierEntry {
            modifier: GpModifier::Armature {
                invert_vertex_group: false,
                use_bone_envelopes: false,
                preserve_volume: false,
            },
            influence: GpInfluence {
                layer_pass: Some(3),
                ..Default::default()
            },
        });
        db.add_layer(ink);
        scene.register_grease_pencil(db);

        // Fractional time t = 0.5 / 24 -> frame_f64 = 0.5 (quarter way between frame 0 and 2).
        let half = scene
            .evaluate_at(0.5 / GP_DEFAULT_FPS)
            .expect("fractional frame");
        assert_eq!(half.gp_strokes.len(), 1);
        let ev = &half.gp_strokes[0];
        assert!((ev.props.translation[0] - 0.5).abs() < 1e-4, "tr {:?}", ev.props.translation);
        assert!((ev.props.rotation_deg - 22.5).abs() < 1e-4, "rot {}", ev.props.rotation_deg);
        assert!((ev.props.scale[0] - 1.5).abs() < 1e-4, "scale {:?}", ev.props.scale);
        assert!((ev.props.opacity - 0.8).abs() < 1e-4, "opacity {}", ev.props.opacity);
        assert!(
            (ev.stroke.points[0].co[0] - 1.0).abs() < 1e-4,
            "inline Armature modifier at t=0.5/24 must deform x=1.0, got {:?}",
            ev.stroke.points[0].co
        );

        // Motion blur across 3 shutter steps centered at frame 1 (shutter 2 -> frames 0, 1, 2).
        if let Some(d) = scene.grease_pencil_datablocks.get_mut("hero") {
            d.motion_blur = GpMotionBlurSettings {
                enabled: true,
                shutter_frames: 2.0,
                steps: 3,
            };
        }
        scene.depsgraph.mark_pose_dirty();
        scene.datablocks.invalidate_frames();
        let mb = scene
            .evaluate_at(1.0 / GP_DEFAULT_FPS)
            .expect("motion blur frame");
        assert_eq!(mb.gp_strokes.len(), 3);
        let mut xs: Vec<f32> = mb.gp_strokes.iter().map(|s| s.stroke.points[0].co[0]).collect();
        xs.sort_by(|a, b| a.total_cmp(b));
        assert!(
            (xs[0] - 0.0).abs() < 1e-4 && (xs[1] - 2.0).abs() < 1e-4 && (xs[2] - 4.0).abs() < 1e-4,
            "sub-frame rig poses must vary across shutter steps: {xs:?}"
        );
    }

    #[test]
    fn gp_onion_skin_respects_per_layer_toggle_subframe_poses_and_keyframe_filter_all_modes() {
        use crate::grease_pencil::{
            GpKeyframeType, GpLayer, GpOnionMode, GpOnionSettings, GpPoint, GpStroke,
            GreasePencilDatablock, GP_DEFAULT_FPS,
        };

        let mut scene = UnifiedScene::from_forma_script(
            "gp_onion_m6",
            Some("a = box(0.2, 0.2, 0.2)"),
        )
        .expect("scene");
        let mut rig = RigSystem::new();
        rig.skeleton
            .add_bone(rigging::RigBone::new("root", None, Vec3::ZERO, Vec3::Z))
            .unwrap();
        scene.rig = Some(rig);
        scene.set_bone_keyframes(vec![
            BoneKeyframe {
                bone: "root".to_string(),
                time_s: 0.0,
                rotation_deg: [0.0; 3],
                position_offset: Some([0.0, 0.0, 0.0]),
                ease: Some("linear".to_string()),
            },
            BoneKeyframe {
                bone: "root".to_string(),
                time_s: 4.0 / GP_DEFAULT_FPS,
                rotation_deg: [0.0; 3],
                position_offset: Some([4.0, 0.0, 0.0]),
                ease: Some("linear".to_string()),
            },
        ]);

        let mut bone_names = Vec::new();
        let p0 = GpPoint::new(0.0, 0.0, 0.0)
            .with_bone_weights(&mut bone_names, &[("root".to_string(), 1.0)]);
        let p1 = GpPoint::new(0.0, 1.0, 0.0)
            .with_bone_weights(&mut bone_names, &[("root".to_string(), 1.0)]);

        let mut ink = GpLayer::new("ink");
        ink.use_onion_skinning = true;
        ink.add_stroke(0, GpStroke::new(vec![p0, p1]));
        ink.add_stroke(2, GpStroke::new(vec![p0, p1]));
        ink.add_stroke(4, GpStroke::new(vec![p0, p1]));
        ink.set_frames_type(&[2], GpKeyframeType::Extreme);

        let mut sketch = GpLayer::new("sketch");
        sketch.use_onion_skinning = false;
        sketch.add_stroke(0, GpStroke::new(vec![p0, p1]));
        sketch.add_stroke(2, GpStroke::new(vec![p0, p1]));
        sketch.add_stroke(4, GpStroke::new(vec![p0, p1]));
        sketch.set_frames_type(&[0, 2, 4], GpKeyframeType::Extreme);

        let mut db = GreasePencilDatablock::new("hero");
        db.armature_entity = Some("hero_obj".to_string());
        db.bone_names = bone_names;
        db.onion = GpOnionSettings {
            enabled: true,
            mode: GpOnionMode::Absolute,
            num_before: 2,
            num_after: 0,
            frame_step: 2,
            keyframe_type_filter: Some(GpKeyframeType::Extreme),
            selected_frames: vec![0, 2],
            ..Default::default()
        };
        db.add_layer(ink);
        db.add_layer(sketch);
        scene.register_grease_pencil(db);

        for mode in [GpOnionMode::Absolute, GpOnionMode::Relative, GpOnionMode::Selected] {
            scene.grease_pencil_datablocks.get_mut("hero").unwrap().onion.mode = mode;
            let ghosts = scene.evaluate_onion_skin_at_frame(4, &BTreeMap::new());
            assert_eq!(
                ghosts.len(),
                1,
                "mode {mode:?}: only layer 0 frame 2 (Extreme, use_onion_skinning=true) must emit"
            );
            assert_eq!(ghosts[0].layer_index, 0);
            assert!((ghosts[0].onion_fade.unwrap() - 0.5).abs() < 1e-6);
            assert!(
                (ghosts[0].stroke.points[0].co[0] - 2.0).abs() < 1e-4,
                "mode {mode:?}: ghost frame 2 must sample bone pose at t=2/24 (x=2.0), got {:?}",
                ghosts[0].stroke.points[0].co
            );
        }
    }

    #[test]
    fn gp_parameters_applies_db_layer_material_and_modifier_paths() {
        use crate::grease_pencil::{
            GpInfluence, GpLayer, GpModifier, GpModifierEntry, GpPoint, GpStroke,
            GreasePencilDatablock,
        };

        let mut scene = UnifiedScene::from_forma_script(
            "gp_params_m6",
            Some("a = box(0.2, 0.2, 0.2)"),
        )
        .expect("scene");
        let mut p0 = GpPoint::new(0.0, 0.0, 0.0);
        p0.radius = 0.1;
        let mut p1 = GpPoint::new(1.0, 0.0, 0.0);
        p1.radius = 0.1;
        let mut stroke = GpStroke::new(vec![p0, p1]);
        stroke.cyclic = true;
        let mut ink = GpLayer::new("ink");
        ink.add_stroke(0, stroke);
        let mut db = GreasePencilDatablock::new("hero");
        db.modifier_stack.modifiers.push(GpModifierEntry {
            modifier: GpModifier::Thickness {
                factor: 1.0,
                use_weight_factor: false,
            },
            influence: GpInfluence::default(),
        });
        db.add_layer(ink);
        scene.register_grease_pencil(db);

        let k = |v: f32| vec![motion::ScalarKeyframe::new(0.0, v)];
        scene.set_gp_parameter("gp:hero/opacity", k(0.9));
        scene.set_gp_parameter("gp:hero/ink/opacity", k(0.4));
        scene.set_gp_parameter("gp:hero/ink/offset_x", k(1.5));
        scene.set_gp_parameter("gp:hero/ink/offset_y", k(-0.5));
        scene.set_gp_parameter("gp:hero/ink/offset_z", k(0.25));
        scene.set_gp_parameter("gp:hero/layer/ink/rotation_deg", k(45.0));
        scene.set_gp_parameter("gp:hero/ink/scale_x", k(2.0));
        scene.set_gp_parameter("gp:hero/ink/scale_y", k(3.0));
        scene.set_gp_parameter("gp:hero/ink/scale_z", k(4.0));
        scene.set_gp_parameter("gp:hero/material/pencil/color_r", k(0.2));
        scene.set_gp_parameter("gp:hero/material/pencil/color_g", k(0.3));
        scene.set_gp_parameter("gp:hero/material/pencil/color_b", k(0.4));
        scene.set_gp_parameter("gp:hero/material/pencil/color_a", k(0.5));
        scene.set_gp_parameter("gp:hero/material/pencil/fill_color_r", k(0.6));
        scene.set_gp_parameter("gp:hero/material/pencil/fill_color_g", k(0.7));
        scene.set_gp_parameter("gp:hero/material/pencil/fill_color_b", k(0.8));
        scene.set_gp_parameter("gp:hero/material/pencil/fill_color_a", k(0.9));
        scene.set_gp_parameter("gp:hero/material/pencil/fill_opacity", k(0.25));
        scene.set_gp_parameter("gp:hero/modifier/0/factor", k(2.5));

        let frame = scene.evaluate_at(0.0).expect("evaluated");
        assert_eq!(frame.gp_strokes.len(), 1);
        let ev = &frame.gp_strokes[0];
        assert!((ev.props.opacity - 0.4).abs() < 1e-5, "layer opacity wins: {}", ev.props.opacity);
        assert!((ev.props.translation[0] - 1.5).abs() < 1e-5);
        assert!((ev.props.translation[1] + 0.5).abs() < 1e-5);
        assert!((ev.props.translation[2] - 0.25).abs() < 1e-5);
        assert!((ev.props.rotation_deg - 45.0).abs() < 1e-5);
        assert!((ev.props.scale[0] - 2.0).abs() < 1e-5);
        assert!((ev.props.scale[1] - 3.0).abs() < 1e-5);
        assert!((ev.props.scale[2] - 4.0).abs() < 1e-5);
        assert!((ev.stroke.points[0].color[0] - 0.2).abs() < 1e-5);
        assert!((ev.stroke.points[0].color[1] - 0.3).abs() < 1e-5);
        assert!((ev.stroke.points[0].color[2] - 0.4).abs() < 1e-5);
        assert!((ev.stroke.points[0].color[3] - 0.5).abs() < 1e-5);
        assert!((ev.stroke.fill_color[0] - 0.6).abs() < 1e-5);
        assert!((ev.stroke.fill_color[1] - 0.7).abs() < 1e-5);
        assert!((ev.stroke.fill_color[2] - 0.8).abs() < 1e-5);
        assert!((ev.stroke.fill_color[3] - 0.9).abs() < 1e-5);
        assert!((ev.stroke.fill_opacity - 0.25).abs() < 1e-5);
        assert!(
            (ev.stroke.points[0].radius - 0.25).abs() < 1e-5,
            "modifier/0/factor=2.5 must scale radius 0.1 -> 0.25, got {}",
            ev.stroke.points[0].radius
        );
    }

    #[test]
    fn batch_c_volume_grids_modifier_fcurves_and_cloth_passive_mesh_collision() {
        use crate::unified_scene::types::{RigidBodyKind, RigidShapeKind};

        let mut scene = UnifiedScene::from_forma_script(
            "batch_c_scene",
            Some(
                "floor_mesh = box(2.0, 2.0, 0.2)\n\
                 drape = box(0.6, 0.6, 0.04)",
            ),
        )
        .expect("scene builds");
        {
            let mut p = scene.effective_poly_part("drape").expect("drape").as_ref().clone();
            for v in &mut p.verts {
                v.z += 0.12;
            }
            scene.update_part_geometry("drape", p).expect("lift drape");
        }

        // 1. Modifier F-Curve animation changes vertex displacement cleanly over time.
        scene
            .set_entity_modifier_stack(
                "drape",
                geometry::modifiers::ModifierStack {
                    modifiers: vec![geometry::modifiers::ModifierEntry {
                        id: "disp".into(),
                        enabled: true,
                        kind: geometry::modifiers::ModifierKind::Displace {
                            strength: 0.0,
                            mid_level: 0.0,
                            direction: "normal".into(),
                        },
                    }],
                },
            )
            .expect("modifier stack set");
        scene.set_modifier_fcurve(
            "drape",
            0,
            "strength",
            vec![
                motion::ScalarKeyframe::new(0.0, 0.0),
                motion::ScalarKeyframe::new(1.0, 0.25),
            ],
            motion::FcurveSpec::default(),
        );
        let f0 = scene.evaluate_at(0.0).expect("t=0");
        let f1 = scene.evaluate_at(1.0).expect("t=1");
        let max_y_0 = f0.parts["drape"]
            .mesh_data
            .vertices
            .iter()
            .map(|v| v.pos[1])
            .fold(f32::NEG_INFINITY, f32::max);
        let max_y_1 = f1.parts["drape"]
            .mesh_data
            .vertices
            .iter()
            .map(|v| v.pos[1])
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            max_y_1 > max_y_0 + 0.05,
            "animated modifier strength must displace mesh height: t0={max_y_0}, t1={max_y_1}"
        );

        // 2. VolumeGrid3D forwarded cleanly into JolteonCpu render (`K-SIM21`).
        scene
            .attach_volume_sim(
                "flame",
                motion::VolumeSimConfig {
                    dims: [8, 8, 8],
                    bounds_min: [-0.4, 0.0, -0.4],
                    bounds_max: [0.4, 0.8, 0.4],
                    ..Default::default()
                },
            )
            .expect("attach volume");
        scene
            .step_volume_sim(
                "flame",
                0.05,
                &[motion::VolumeEmitter {
                    center: [0.0, 0.35, 0.0],
                    radius: 0.35,
                    density_rate: 8.0,
                    temperature_target: 1.0,
                    fuel_rate: 2.0,
                    velocity: [0.0, 1.0, 0.0],
                    color: [1.0, 0.5, 0.2],
                }],
            )
            .expect("step volume");
        let cam = render_gpu::camera::Camera3D {
            eye: glam::Vec3::new(0.0, 0.4, 2.2),
            target: glam::Vec3::new(0.0, 0.35, 0.0),
            up: glam::Vec3::Y,
            fov_deg: 42.0,
            ..Default::default()
        };
        let (_, vol_img, _) = scene
            .render_frame_with_backend_raw_ex(
                RenderBackend::JolteonCpu {
                    path_traced: true,
                    spp: 2,
                },
                None,
                32,
                32,
                &cam,
                0.0,
                [0.0, 0.0, 0.0, 1.0],
                glam::Vec3::new(1.0, 2.0, 1.0),
                &Default::default(),
            )
            .expect("JolteonCpu with volume grid renders");
        assert!(vol_img.chunks_exact(4).any(|px| px[0] > 5 || px[1] > 5 || px[2] > 5));

        // 3. K-SIM1 cloth passive rigid mesh collision inside `step_cloth` (~0.5s free fall stops at passive floor +0.10m Z).
        scene
            .attach_rigid_body_entity(
                "floor_mesh",
                RigidBodyKind::Passive,
                RigidShapeKind::Box,
                0.0,
                0.5,
                0.0,
            )
            .expect("passive floor rigid body");
        scene
            .attach_cloth_entity("drape", "root", 0.2)
            .expect("cloth attached");
        let mut disp = 0.0f32;
        for step_i in 1..=30 {
            disp = scene
                .step_cloth(step_i as f32 / 60.0, 2, 1.0 / 120.0)
                .expect("step cloth");
        }
        assert!(disp.is_finite());
        let min_cloth_z = scene.active_cloths["drape"]
            .positions
            .iter()
            .map(|p| p[2])
            .fold(f32::INFINITY, f32::min);
        assert!(
            min_cloth_z > 0.08,
            "cloth must rest above passive floor_mesh top (+0.10m Z) after 0.5s fall: min_cloth_z={min_cloth_z}"
        );

        // 4. K-SIM21 VolumeGrid3D renders through AetheriaWgpu NprV3 TextureDimension::D3 pass.
        let mut gpu_scene = UnifiedScene::from_forma_script("gpu_vol_scene", None).expect("empty scene");
        gpu_scene.render_profile = Some(render_gpu::RenderProfile::NprV3);
        gpu_scene
            .attach_volume_sim(
                "gpu_flame",
                motion::VolumeSimConfig {
                    dims: [10, 12, 10],
                    bounds_min: [-0.6, 0.0, -0.6],
                    bounds_max: [0.6, 1.2, 0.6],
                    ..Default::default()
                },
            )
            .expect("attach gpu_flame");
        gpu_scene
            .step_volume_sim(
                "gpu_flame",
                0.05,
                &[motion::VolumeEmitter {
                    center: [0.0, 0.45, 0.0],
                    radius: 0.4,
                    density_rate: 12.0,
                    temperature_target: 3.5,
                    fuel_rate: 4.0,
                    velocity: [0.0, 0.8, 0.0],
                    color: [0.95, 0.45, 0.15],
                }],
            )
            .expect("step gpu_flame");
        let mut renderer = render_gpu::RigRenderer::new().expect("headless renderer");
        let gpu_cam = render_gpu::camera::Camera3D {
            eye: glam::Vec3::new(0.0, 0.55, 2.4),
            target: glam::Vec3::new(0.0, 0.5, 0.0),
            up: glam::Vec3::Y,
            fov_deg: 42.0,
            ..Default::default()
        };
        let (_, gpu_rgba) = gpu_scene
            .render_frame_rgba(
                &mut renderer,
                64,
                64,
                &gpu_cam,
                0.0,
                [0.02, 0.02, 0.04, 1.0],
                glam::Vec3::new(0.4, 0.8, 0.6),
            )
            .expect("GPU volume render through UnifiedScene must succeed");
        let center_px = (32 * 64 + 32) * 4;
        assert!(
            gpu_rgba[center_px] > gpu_rgba[0] + 40 && gpu_rgba[center_px] > gpu_rgba[center_px + 2],
            "UnifiedScene GPU Texture3D volume center pixel must show warm plume over bg: center={:?}, corner={:?}",
            &gpu_rgba[center_px..center_px + 4],
            &gpu_rgba[0..4]
        );
    }
}
