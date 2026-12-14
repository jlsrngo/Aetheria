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
                // Bypass the hide check for mask-source evaluation.
                let mut unhidden_owner;
                let layer_ref = if !eff_vis {
                    unhidden_owner = layer.clone();
                    unhidden_owner.hide = false;
                    &unhidden_owner
                } else {
                    layer
                };
                // K-GP24: layer properties (translation/rotation/scale/
                // opacity) evaluated at the same GP frame.
                // D1: TimeOffset stack entries shift the sampling frame.
                let sample_frame = datablock.modifier_stack.mapped_frame(frame);
                let sample_frame_f64 = sample_frame as f64 + (frame_f64 - frame as f64);
                let mut layer_props = layer_ref.layer_props_at(sample_frame);
                layer_props.opacity *= group_opacity;
                // K-GP24: layer material override wins over the
                // stroke `material_index` lookup.
                let layer_material = layer_ref.material.clone();
                // K-GP6: first mask wins (v1).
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
                    evaluated.points = stroke.evaluated_points(4);
                    // D1: modifier stack (object space, before armature).
                    let pieces = datablock.modifier_stack.apply(
                        &evaluated,
                        sample_frame,
                        &layer_ref.name,
                        &mut bone_names_local,
                    );
                    // D7: shader FX (stroke-space) after modifiers.
                    let pieces: Vec<_> = pieces
                        .into_iter()
                        .flat_map(|p| {
                            crate::grease_pencil::gp_apply_shader_fx(
                                vec![p],
                                &datablock.shader_fx,
                            )
                        })
                        .collect();
                    for piece in pieces {
                    let mut evaluated = piece;
                    // D3: shrinkwrap entries resolve against scene meshes.
                    for entry in &datablock.modifier_stack.modifiers {
                        let crate::grease_pencil::GpModifier::Shrinkwrap {
                            target_entity,
                            mode,
                        } = &entry.modifier
                        else {
                            continue;
                        };
                        if !entry
                            .influence
                            .passes(&evaluated, &layer_ref.name, &bone_names_local)
                        {
                            continue;
                        }
                        let mesh = shrinkwrap_cache
                            .entry(target_entity.clone())
                            .or_insert_with(|| {
                                self.effective_poly_part(target_entity).ok()
                            })
                            .clone();
                        if let Some(mesh) = mesh {
                            let wrapped = crate::grease_pencil::gp_shrinkwrap_mode(
                                &evaluated, &mesh, *mode,
                            );
                            evaluated = crate::grease_pencil::gp_blend_stroke_pair_public(
                                &evaluated,
                                &wrapped,
                                entry.influence.influence,
                            );
                        }
                    }
                    // K-GP15: multi-bone armature deform, then layer parenting.
                    if datablock.armature_entity.is_some() && !poses.is_empty() {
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
            }
        }
        out
    }

    /// K-GP17: onion ghost strokes around `frame` from datablocks with
    /// onion skinning enabled. Ghosts carry `onion_fade` (alpha scale,
    /// halving per step when fading) and before/after direction;
    /// invisible (mask-source) layers are excluded.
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
            if !o.enabled {
                continue;
            }
            let frames: Vec<(i32, bool)> = match o.mode {
                GpOnionMode::Absolute => {
                    let step = o.frame_step.max(1);
                    (1..=o.num_before.max(0))
                        .map(|i| (frame - i * step, true))
                        .chain((1..=o.num_after.max(0)).map(|i| (frame + i * step, false)))
                        .collect()
                }
                GpOnionMode::Relative => {
                    let mut keys: Vec<i32> = datablock
                        .layers
                        .iter()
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
                GpOnionMode::Selected => o
                    .selected_frames
                    .iter()
                    .filter(|f| **f != frame)
                    .map(|f| (*f, *f < frame))
                    .collect(),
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
            for mut evaluated in self.evaluate_grease_pencil_at_frame_with_poses(f, poses) {
                let Some(&(fade, before)) = fade_by_db_frame.get(&(evaluated.datablock.clone(), f))
                else {
                    continue;
                };
                if !evaluated.layer_visible {
                    continue;
                }
                evaluated.onion_fade = Some(fade);
                evaluated.onion_before = before;
                out.push(evaluated);
            }
        }
        out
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

        let poses = if let Some(ref rig) = working_rig {
            rig.evaluate()?
        } else {
            BTreeMap::new()
        };

        let mut parts = BTreeMap::new();
        // K-REN22: active view layer primary-visibility filtering (v1
        // semantics: excluded entities produce no part this frame).
        let active_layer = self.active_view_layer_spec().cloned();
        if active_layer.as_ref().is_some_and(|l| !l.use_for_rendering) {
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
            });
        }
        for id in &self.build_order {
            let Some(ent) = self.entities.get(id) else {
                continue;
            };
            if active_layer.as_ref().is_some_and(|l| l.excludes_entity(&ent.id)) {
                continue;
            }
            let poly = self.effective_poly_part(&ent.id)?;
            let active_bank = working_rig
                .as_ref()
                .and_then(|r| r.shape_keys.get(&ent.forma_part))
                .filter(|b| b.targets.values().any(|t| t.weight.clamp(0.0, 1.0) > 1e-6));
            let morphed_poly_opt: Option<PolyMesh> = active_bank.map(|bank| {
                let mut cloned = (*poly).clone();
                let mut pos_buf: Vec<[f32; 3]> = cloned
                    .verts
                    .iter()
                    .map(|v| [v.x as f32, v.y as f32, v.z as f32])
                    .collect();
                bank.apply_in_place(&mut pos_buf);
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

            let mut mesh_data = if let Some(sb) = self.active_cloths.get(&ent.id) {
                // K-SIM20: baked point cache wins for deterministic scrubbing.
                let cached = self.sample_cloth_cache(&ent.id, time_s).and_then(|positions| {
                    (positions.len() == sb.positions.len()).then_some({
                        let mut c = sb.clone();
                        c.positions = positions;
                        c
                    })
                });
                let simulated = cached.as_ref().unwrap_or(sb).to_forma_mesh(eval_poly);
                poly_mesh_to_mesh_data(&simulated)
            } else if let Some(ref rig) = working_rig {
                if rig.bindings.contains_key(&ent.forma_part) {
                    build_skinned_mesh_data_with_poses(
                        eval_poly,
                        rig,
                        &poses,
                        &ent.forma_part,
                        true,
                    )?
                } else if morphed_poly_opt.is_some() {
                    poly_mesh_to_mesh_data(eval_poly)
                } else {
                    let geom_hash = mesh_deterministic_hash(eval_poly);
                    let (cached_mesh, hit) =
                        self.datablocks
                            .get_or_build_rest_mesh(&ent.id, geom_hash, || {
                                poly_mesh_to_mesh_data(eval_poly)
                            });
                    if hit {
                        self.depsgraph.record_mesh_view_hit();
                    } else {
                        self.depsgraph.record_mesh_view_miss();
                    }
                    (*cached_mesh).clone()
                }
            } else if morphed_poly_opt.is_some() {
                poly_mesh_to_mesh_data(eval_poly)
            } else {
                let geom_hash = mesh_deterministic_hash(eval_poly);
                let (cached_mesh, hit) =
                    self.datablocks
                        .get_or_build_rest_mesh(&ent.id, geom_hash, || {
                            poly_mesh_to_mesh_data(eval_poly)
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
                        if let Some(body) = world.bodies.get(&comp.body_id) {
                            let drot = (body.rotation * comp.init_rotation.inverse()).normalize();
                            let dpos = body.position - comp.init_position;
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

        // K-GP-A3: Grease Pencil strokes at this scene time
        // (GP frame = round(time_s * GP_DEFAULT_FPS)).
        let gp_frame = (time_s.max(0.0) * crate::grease_pencil::GP_DEFAULT_FPS).round() as i32;
        let mut gp_strokes = self.evaluate_grease_pencil_at_frame_with_poses(gp_frame, &poses);
        // K-GP25 render: GP motion blur by shutter accumulation. When
        // any datablock enables it, the whole GP evaluation is sampled
        // over the shutter window and alpha-weighted equally.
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
                    let f = gp_frame as f64 + frac * (*shutter as f64);
                    for mut s in
                        self.evaluate_grease_pencil_at_frame_f64_with_poses(f, &poses)
                    {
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

        // K-GP24: resolved GP parameter overrides at this scene time.
        let gp_parameters = self.evaluate_gp_parameters(time_s);
        if !gp_parameters.is_empty() {
            for ev in &mut gp_strokes {
                let layer_name = self
                    .grease_pencil_datablocks
                    .get(&ev.datablock)
                    .and_then(|d| d.layers.get(ev.layer_index))
                    .map(|l| l.name.as_str())
                    .unwrap_or("");
                let db_prefix = format!("gp:{}/", ev.datablock);
                let layer_prefix = format!("gp:{}/{}/", ev.datablock, layer_name);
                for (path, val) in &gp_parameters {
                    let key = if let Some(k) = path.strip_prefix(&layer_prefix) {
                        k
                    } else if let Some(k) = path.strip_prefix(&db_prefix) {
                        k
                    } else {
                        continue;
                    };
                    let v = *val as f32;
                    match key {
                        "opacity" => ev.props.opacity = v.clamp(0.0, 1.0),
                        "thickness" => {
                            for p in &mut ev.stroke.points {
                                p.pressure = (p.pressure * v).max(0.0);
                                if p.radius > 0.0 {
                                    p.radius = (p.radius * v).max(0.0);
                                }
                            }
                        }
                        "offset_x" => ev.props.translation[0] += v,
                        "offset_y" => ev.props.translation[1] += v,
                        "offset_z" => ev.props.translation[2] += v,
                        _ => {}
                    }
                }
            }
        }

        Ok(EvaluatedSceneFrame {
            time_s,
            poses,
            motion_applied_bones,
            parts,
            camera_params,
            light_params,
            gp_strokes,
            gp_parameters,
        })
    }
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
}
