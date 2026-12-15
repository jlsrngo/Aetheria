//! Action sequences, conditioning, modifiers, stroke FX, lip-sync, and keyframes.
use super::prelude::*;
use super::*;

impl UnifiedScene {
    /// Deterministic action-verb parser delegated directly to `motion-core`.
    pub fn parse_action_sequence_from_prompt(prompt: &str, actor: &str) -> CharacterActionSequence {
        motion::parse_action_sequence_from_prompt(prompt, actor)
    }

    /// Compiles a semantic [`CharacterActionSequence`] inside `motion-core` and binds the
    /// resulting `aetheria.universal-motion/v1` timeline to this scene's `SimulationWorld`.
    pub fn apply_character_action_sequence(
        &mut self,
        seq: &CharacterActionSequence,
    ) -> Result<usize, String> {
        let compiled = motion::compile_character_action_sequence(seq)?;
        self.motion_phase_tags = compiled.phase_tags;
        self.set_motion_doc(&compiled.motion_doc_json, compiled.duration_s)
    }

    /// Runs Hullyeah mesh conditioning on a single entity while preserving Forma ownership,
    /// UVs, normals, material slots, face tags, rig bindings, and recording provenance on [`SceneEntity`].
    pub fn condition_part_with_hullyeah(
        &mut self,
        entity_id: &str,
        op: ConditioningOp,
    ) -> Result<ConditioningProvenance, String> {
        let (forma_part, src_rev) = {
            let ent = self.entities.get(entity_id).ok_or_else(|| {
                format!("[CHECK] condition_part_with_hullyeah: unknown entity '{entity_id}'")
            })?;
            (ent.forma_part.clone(), ent.mesh_revision)
        };
        let poly = self.session.get_poly_part(&forma_part)?;
        let (conditioned, prov) =
            hullyeah_condition_forma_mesh(&poly, entity_id, src_rev, op, (src_rev as u32) + 100);
        let new_bounds = poly_bbox(&conditioned);
        // Re-bind skinning weights on this part if vertex topology changed and a rig binding exists.
        if let Some(ref mut rig) = self.rig {
            if let Some(existing) = rig.bindings.get(&forma_part).cloned() {
                if existing.vertex_weights.len() != conditioned.verts.len() {
                    let rebound = if existing.bone_names.len() == 1 {
                        bind_forma_mesh_rigid(
                            &forma_part,
                            &conditioned,
                            &rig.skeleton,
                            &existing.bone_names[0],
                        )?
                    } else {
                        bind_forma_mesh_auto(
                            &forma_part,
                            &conditioned,
                            &rig.skeleton,
                            Some(&existing.bone_names),
                            2.5,
                        )?
                    };
                    rig.bindings.insert(forma_part.clone(), rebound);
                }
            }
        }
        let new_hash = mesh_deterministic_hash(&conditioned);
        let conditioned_has_uvs = poly_has_uvs(&conditioned);
        self.session.set_poly_part(&forma_part, conditioned)?;
        if let Some(ent) = self.entities.get_mut(entity_id) {
            ent.mesh_revision = prov.output_revision;
            ent.conditioning_provenance = Some(prov.clone());
            ent.bounds = new_bounds;
        }
        self.depsgraph.mark_part_geometry_dirty(entity_id, new_hash);
        if conditioned_has_uvs {
            self.depsgraph
                .mark_part_uv_clean(entity_id, new_hash, false);
        }
        if self.rig.is_some() {
            self.depsgraph.mark_part_rig_clean(entity_id);
        }
        self.datablocks.invalidate_entity_materials(entity_id);
        self.datablocks.invalidate_frames();
        if let Some(spec) = self.cloth_bindings.get(entity_id).cloned() {
            let _ = self.attach_cloth_entity(entity_id, &spec.parent_bone, 0.20)?;
        }
        Ok(prov)
    }

    /// Updates the Forma geometry of a single entity and invalidates ONLY that entity's
    /// downstream UV/Rig/Material/Pose dependency nodes and datablocks (leaving sibling parts clean).
    pub fn update_part_geometry(
        &mut self,
        entity_id: &str,
        new_poly: PolyMesh,
    ) -> Result<bool, String> {
        let forma_part = self
            .entities
            .get(entity_id)
            .ok_or_else(|| format!("[CHECK] update_part_geometry: unknown entity '{entity_id}'"))?
            .forma_part
            .clone();
        let new_hash = mesh_deterministic_hash(&new_poly);
        let new_bounds = poly_bbox(&new_poly);
        let has_uvs = poly_has_uvs(&new_poly);
        self.session.set_poly_part(&forma_part, new_poly)?;
        if let Some(ent) = self.entities.get_mut(entity_id) {
            ent.mesh_revision = ent.mesh_revision.saturating_add(1);
            ent.bounds = new_bounds;
        }
        let changed = self.depsgraph.mark_part_geometry_dirty(entity_id, new_hash);
        if has_uvs {
            self.depsgraph
                .mark_part_uv_clean(entity_id, new_hash, false);
        }
        self.datablocks.invalidate_entity_materials(entity_id);
        self.datablocks.invalidate_frames();
        Ok(changed)
    }

    /// Evaluates an entity's rest `PolyMesh` with any active non-destructive [`geometry::modifiers::ModifierStack`].
    pub fn effective_poly_part(&self, entity_id: &str) -> Result<Arc<PolyMesh>, String> {
        self.effective_poly_part_at(entity_id, 0.0)
    }

    /// Time-aware modifier-stack evaluation applying any animated `modifier_fcurves` per frame.
    pub fn effective_poly_part_at(
        &self,
        entity_id: &str,
        time_s: f32,
    ) -> Result<Arc<PolyMesh>, String> {
        let (forma_part, rev) = self
            .entities
            .get(entity_id)
            .map(|e| (e.forma_part.as_str(), e.mesh_revision as u32))
            .unwrap_or((entity_id, 1));
        let base = self.session.get_poly_part(forma_part)?;
        if let Some(stack) = self.modifier_stacks.get(entity_id) {
            if stack.modifiers.iter().any(|m| m.enabled) {
                let has_anim = self
                    .modifier_fcurves
                    .keys()
                    .any(|(eid, _, _)| eid == entity_id);
                if !has_anim {
                    let evaluated = stack.evaluate(&base, rev.saturating_mul(100).max(1))?;
                    return Ok(Arc::new(evaluated));
                }
                let mut animated = stack.clone();
                let t = time_s.max(0.0);
                for ((eid, idx, field), (keys, spec)) in &self.modifier_fcurves {
                    if eid != entity_id {
                        continue;
                    }
                    let Some(entry) = animated.modifiers.get_mut(*idx) else {
                        continue;
                    };
                    let val = motion::interpolate_keyframes_scalar_ex(keys, t, 0.0, spec) as f64;
                    if !val.is_finite() {
                        continue;
                    }
                    use geometry::modifiers::ModifierKind as K;
                    match (&mut entry.kind, field.as_str()) {
                        (K::Bevel { width, .. }, "width") => *width = val.max(0.0),
                        (K::Solidify { thickness, .. }, "thickness") => *thickness = val,
                        (K::Solidify { offset, .. }, "offset") => *offset = val,
                        (K::DeformSimple { amount, .. }, "amount") => *amount = val,
                        (K::Repair { weld_eps }, "weld_eps") => *weld_eps = val.max(0.0),
                        (K::Array { count, .. }, "count") => *count = val.round().max(1.0) as usize,
                        (K::Screw { angle_deg, .. }, "angle_deg") => *angle_deg = val,
                        (K::Screw { screw_offset, .. }, "screw_offset") => *screw_offset = val,
                        (K::Cast { factor, .. }, "factor") => *factor = val,
                        (K::Cast { radius, .. }, "radius") => *radius = val.max(0.0),
                        (K::Smooth { factor, .. }, "factor")
                        | (K::SmoothBlender { factor, .. }, "factor")
                        | (K::CorrectiveSmooth { factor, .. }, "factor") => *factor = val,
                        (K::CorrectiveSmooth { scale, .. }, "scale") => *scale = val,
                        (K::Wave { height, .. }, "height") => *height = val,
                        (K::Wave { width, .. }, "width") => *width = val.max(1e-4),
                        (K::Wave { time_offset, .. }, "time_offset") => *time_offset = val,
                        (K::Displace { strength, .. }, "strength") => *strength = val,
                        (K::Displace { mid_level, .. }, "mid_level") => *mid_level = val,
                        (K::EdgeSplit { split_angle_deg }, "split_angle_deg") => *split_angle_deg = val,
                        (K::Shrinkwrap { offset, .. }, "offset") => *offset = val,
                        (K::Wireframe { thickness, .. }, "thickness") => *thickness = val.max(0.0),
                        (K::Wireframe { offset, .. }, "offset") => *offset = val,
                        (K::Decimate { ratio, .. }, "ratio") => *ratio = val.clamp(0.01, 1.0),
                        (K::Subsurf { levels, .. }, "levels")
                        | (K::SubsurfLimit { levels, .. }, "levels") => {
                            *levels = val.round().clamp(0.0, 5.0) as u8;
                        }
                        _ => {}
                    }
                }
                let evaluated = animated.evaluate(&base, rev.saturating_mul(100).max(1))?;
                return Ok(Arc::new(evaluated));
            }
        }
        Ok(base)
    }

    /// Registers or updates an F-Curve driving one scalar modifier-stack parameter.
    pub fn set_modifier_fcurve(
        &mut self,
        entity_id: &str,
        modifier_index: usize,
        param: &str,
        keys: Vec<motion::ScalarKeyframe>,
        spec: motion::FcurveSpec,
    ) {
        self.modifier_fcurves.insert(
            (entity_id.to_string(), modifier_index, param.to_string()),
            (keys, spec),
        );
        self.depsgraph.mark_pose_dirty();
        self.datablocks.invalidate_frames();
    }

    /// Attaches or replaces a non-destructive procedural [`geometry::modifiers::ModifierStack`] on an entity,
    /// keeping the base Forma mesh intact while updating bounds, rig bindings (if vertex count changed),
    /// and incremental depsgraph/datablocks.
    pub fn set_entity_modifier_stack(
        &mut self,
        entity_id: &str,
        stack: geometry::modifiers::ModifierStack,
    ) -> Result<(), String> {
        if !self.entities.contains_key(entity_id) {
            return Err(format!(
                "[CHECK] set_entity_modifier_stack: unknown entity '{entity_id}'"
            ));
        }
        if stack.modifiers.is_empty() {
            self.modifier_stacks.remove(entity_id);
        } else {
            self.modifier_stacks.insert(entity_id.to_string(), stack);
        }
        let evaluated = self.effective_poly_part(entity_id)?;
        let new_hash = mesh_deterministic_hash(&evaluated);
        let new_bounds = poly_bbox(&evaluated);
        let has_uvs = poly_has_uvs(&evaluated);
        let forma_part = self.entities[entity_id].forma_part.clone();

        if let Some(ref mut rig) = self.rig {
            if let Some(existing) = rig.bindings.get(&forma_part).cloned() {
                if existing.vertex_weights.len() != evaluated.verts.len() {
                    let rebound = if existing.bone_names.len() == 1 {
                        bind_forma_mesh_rigid(
                            &forma_part,
                            &evaluated,
                            &rig.skeleton,
                            &existing.bone_names[0],
                        )?
                    } else {
                        bind_forma_mesh_auto(
                            &forma_part,
                            &evaluated,
                            &rig.skeleton,
                            Some(&existing.bone_names),
                            2.5,
                        )?
                    };
                    rig.bindings.insert(forma_part, rebound);
                }
            }
        }

        if let Some(ent) = self.entities.get_mut(entity_id) {
            ent.mesh_revision = ent.mesh_revision.saturating_add(1);
            ent.bounds = new_bounds;
        }
        self.depsgraph.mark_part_geometry_dirty(entity_id, new_hash);
        if has_uvs {
            self.depsgraph
                .mark_part_uv_clean(entity_id, new_hash, false);
        }
        if self.rig.is_some() {
            self.depsgraph.mark_part_rig_clean(entity_id);
        }
        self.datablocks.invalidate_entity_materials(entity_id);
        self.datablocks.invalidate_frames();
        Ok(())
    }

    /// Generates and registers an anime 2D-in-3D tubular vector stroke FX part via `geometry::stroke_fx`.
    pub fn add_stroke_fx_part(
        &mut self,
        entity_id: &str,
        spec: &geometry::stroke_fx::AnimeStrokeSpec,
    ) -> Result<(), String> {
        let op_id = (self.entities.len() as u32 + 1).saturating_mul(32);
        let mesh = geometry::stroke_fx::stroke_to_polymesh(spec, op_id)?;
        self.insert_fx_poly_part(entity_id, "stroke_fx", mesh)
    }

    /// Generates and registers an anime sword-slash crescent arc FX part via `geometry::stroke_fx`.
    pub fn add_slash_arc_fx_part(
        &mut self,
        entity_id: &str,
        origin: [f64; 3],
        radius: f64,
        start_deg: f64,
        end_deg: f64,
        max_width: f64,
        segments: usize,
        color: [f32; 4],
    ) -> Result<(), String> {
        let op_id = (self.entities.len() as u32 + 1).saturating_mul(32);
        let mesh = geometry::stroke_fx::generate_slash_arc_mesh(
            origin, radius, start_deg, end_deg, max_width, segments, color, op_id,
        )?;
        self.insert_fx_poly_part(entity_id, "slash_arc_fx", mesh)
    }

    pub(crate) fn insert_fx_poly_part(
        &mut self,
        entity_id: &str,
        role: &str,
        mesh: PolyMesh,
    ) -> Result<(), String> {
        let hash = mesh_deterministic_hash(&mesh);
        let bounds = poly_bbox(&mesh);
        let has_uvs = poly_has_uvs(&mesh);
        self.session.set_poly_part(entity_id, mesh)?;
        self.entities.insert(
            entity_id.to_string(),
            SceneEntity {
                id: entity_id.to_string(),
                parent_id: None,
                parent_bone: None,
                role: role.to_string(),
                rig_group: None,
                material_id: None,
                forma_part: entity_id.to_string(),
                mesh_revision: 1,
                conditioning_provenance: None,
                bounds,
            },
        );
        if !self.build_order.iter().any(|x| x == entity_id) {
            self.build_order.push(entity_id.to_string());
        }
        self.depsgraph.register_entity(entity_id, hash, has_uvs);
        self.datablocks.invalidate_frames();
        Ok(())
    }

    /// Sets an audio RMS envelope `(time_s, rms)` track driving facial `ShapeKeyBank` lip-sync.
    pub fn set_lipsync_rms_track(&mut self, mut samples: Vec<(f32, f32)>, smile_bias: f32) {
        samples.retain(|(t, r)| t.is_finite() && r.is_finite());
        samples.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.lipsync_rms_track = samples;
        self.lipsync_smile_bias = smile_bias.clamp(0.0, 1.0);
        self.depsgraph.mark_pose_dirty();
        self.datablocks.invalidate_frames();
    }

    /// Linearly samples the active lip-sync RMS envelope at `time_s`, if configured.
    pub fn sample_lipsync_rms(&self, time_s: f32) -> Option<f32> {
        if self.lipsync_rms_track.is_empty() {
            return None;
        }
        let t = time_s.max(0.0);
        if t <= self.lipsync_rms_track[0].0 {
            return Some(self.lipsync_rms_track[0].1.clamp(0.0, 1.0));
        }
        let last = *self.lipsync_rms_track.last()?;
        if t >= last.0 {
            return Some(last.1.clamp(0.0, 1.0));
        }
        let idx = self
            .lipsync_rms_track
            .partition_point(|&(kt, _)| kt <= t)
            .saturating_sub(1);
        let (t0, r0) = self.lipsync_rms_track[idx];
        let (t1, r1) = self.lipsync_rms_track[idx + 1];
        let dt = (t1 - t0).max(1e-6);
        let u = ((t - t0) / dt).clamp(0.0, 1.0);
        Some((r0 + (r1 - r0) * u).clamp(0.0, 1.0))
    }

    /// Sets sorted phoneme viseme track entries `(time_s, phoneme, intensity)` driving `ShapeKeyBank`.
    pub fn set_viseme_track(&mut self, mut track: Vec<(f32, String, f32)>) {
        track.retain(|(t, _, w)| t.is_finite() && w.is_finite());
        track.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.viseme_track = track;
        self.depsgraph.mark_pose_dirty();
        self.datablocks.invalidate_frames();
    }

    /// Samples active `(phoneme, intensity)` at `time_s`, if a viseme track is configured.
    pub fn sample_viseme_at(&self, time_s: f32) -> Option<(&str, f32)> {
        if self.viseme_track.is_empty() {
            return None;
        }
        let t = time_s.max(0.0);
        let idx = self
            .viseme_track
            .partition_point(|(kt, _, _)| *kt <= t)
            .saturating_sub(1);
        let (_, ref ph, w) = self.viseme_track[idx];
        Some((ph.as_str(), w.clamp(0.0, 1.0)))
    }

    /// Attaches a procedural `motion::EmitterSpecV1` particle system rendered natively into `NprV3`.
    pub fn add_particle_emitter(
        &mut self,
        id: &str,
        origin_yup: [f32; 3],
        spec: motion::EmitterSpecV1,
        intensity: f32,
    ) {
        self.emitter_specs.retain(|(eid, _, _, _)| eid != id);
        self.emitter_specs
            .push((id.to_string(), origin_yup, spec, intensity.max(0.0)));
        self.datablocks.invalidate_frames();
    }

    /// Adds an animated material parameter keyframe (`metallic`, `roughness`, `emissive`, `base_r/g/b`).
    pub fn add_material_keyframe(&mut self, entity_id: &str, param: &str, time_s: f32, value: f32) {
        if !time_s.is_finite() || !value.is_finite() {
            return;
        }
        self.material_keyframes.push((
            entity_id.to_string(),
            param.trim().to_ascii_lowercase(),
            time_s.max(0.0),
            value,
        ));
        self.material_keyframes.sort_by(|a, b| a.2.total_cmp(&b.2));
        self.datablocks.invalidate_frames();
    }

    /// Registers (or replaces) a reusable slotted action datablock (K-MOT1).
    pub fn register_action(&mut self, clip: motion::ActionClip) -> Result<(), String> {
        clip.validate()?;
        self.action_registry.insert(clip.id.clone(), clip);
        self.depsgraph.mark_pose_dirty();
        self.datablocks.invalidate_frames();
        Ok(())
    }

    /// Attaches per-entity AnimData (K-MOT2): active action/NLA/tweak/
    /// overrides/drivers evaluated in `evaluate_at` through `core/motion`.
    pub fn set_entity_anim_data(
        &mut self,
        entity_id: &str,
        anim: motion::AnimData,
    ) -> Result<(), String> {
        if !self.entities.contains_key(entity_id) {
            return Err(format!("[CHECK] set_entity_anim_data: unknown entity '{entity_id}'"));
        }
        anim.validate(&self.action_registry)?;
        self.anim_data.insert(entity_id.to_string(), anim);
        self.depsgraph.mark_pose_dirty();
        self.datablocks.invalidate_frames();
        Ok(())
    }

    /// K-MOT11: animated material parameter through a full `FcurveSpec`
    /// (extrapolation/modifiers/easing), replacing the legacy linear lerp for
    /// this `(entity, param)`. Legacy `add_material_keyframe` remains sugar
    /// for plain linear tracks.
    pub fn add_material_fcurve(
        &mut self,
        entity_id: &str,
        param: &str,
        keys: Vec<motion::ScalarKeyframe>,
        spec: motion::FcurveSpec,
    ) -> Result<(), String> {
        let keys = motion::normalize_keyframes(keys)?;
        self.material_fcurves.insert(
            (entity_id.to_string(), param.trim().to_ascii_lowercase()),
            (keys, spec),
        );
        self.datablocks.invalidate_frames();
        Ok(())
    }

    /// K-MOT10: camera parameter F-Curve (`fov`, `focus_distance`, `f_stop`).
    pub fn add_camera_fcurve(
        &mut self,
        camera_id: &str,
        param: &str,
        keys: Vec<motion::ScalarKeyframe>,
        spec: motion::FcurveSpec,
    ) -> Result<(), String> {
        let keys = motion::normalize_keyframes(keys)?;
        self.camera_fcurves.insert(
            format!("{camera_id}/{}", param.trim().to_ascii_lowercase()),
            (keys, spec),
        );
        self.datablocks.invalidate_frames();
        Ok(())
    }

    /// Samples a camera parameter at `time_s` (F-Curve path when registered).
    pub fn sample_camera_param(&self, camera_id: &str, param: &str, time_s: f32) -> Option<f32> {
        let key = format!("{camera_id}/{}", param.trim().to_ascii_lowercase());
        self.camera_fcurves
            .get(&key)
            .map(|(keys, spec)| motion::interpolate_keyframes_scalar_ex(keys, time_s.max(0.0), 0.0, spec))
    }

    /// Replaces the scene timeline markers (K-MOT6/K-MOT10).
    pub fn set_timeline_markers(&mut self, markers: Vec<motion::TimelineMarker>) {
        self.timeline_markers = markers;
        self.datablocks.invalidate_frames();
    }

    /// K-REN22: replaces view layers (validates names/duplicates/entity refs).
    pub fn set_view_layers(&mut self, layers: Vec<ViewLayerSpec>) -> Result<(), String> {
        let mut names = std::collections::HashSet::new();
        for layer in &layers {
            layer.validate()?;
            if !names.insert(layer.name.clone()) {
                return Err(format!("[CHECK] duplicate view layer name '{}'", layer.name));
            }
            for e in layer.holdout_entities.iter().chain(layer.indirect_only_entities.iter()) {
                if !e.trim().is_empty() && !self.entities.is_empty() && !self.entities.contains_key(e) {
                    return Err(format!(
                        "[CHECK] view layer '{}' references unknown entity '{e}'",
                        layer.name
                    ));
                }
            }
        }
        self.view_layers = layers;
        if let Some(active) = &self.active_view_layer {
            if !self.view_layers.iter().any(|l| &l.name == active) {
                self.active_view_layer = None;
            }
        }
        self.depsgraph.mark_pose_dirty();
        self.datablocks.invalidate_frames();
        Ok(())
    }

    /// K-REN22: selects the active view layer (`None` clears to all entities).
    pub fn set_active_view_layer(&mut self, name: Option<&str>) -> Result<(), String> {
        match name {
            None => {
                self.active_view_layer = None;
            }
            Some(n) => {
                if !self.view_layers.iter().any(|l| l.name == n) {
                    return Err(format!("[CHECK] unknown view layer '{n}'"));
                }
                self.active_view_layer = Some(n.to_string());
            }
        }
        self.depsgraph.mark_pose_dirty();
        self.datablocks.invalidate_frames();
        Ok(())
    }

    /// K-REN22: the active layer spec, if any.
    pub fn active_view_layer_spec(&self) -> Option<&ViewLayerSpec> {
        let name = self.active_view_layer.as_ref()?;
        self.view_layers.iter().find(|l| &l.name == name)
    }

    /// Active camera id at `time_s` from `CameraCut` markers (K-MOT10).
    pub fn active_camera_id_at(&self, time_s: f32, fallback: &str) -> String {
        motion::active_camera_at(&self.timeline_markers, time_s, fallback)
    }

    /// K-MOT12 kinematic↔ragdoll blend channel (`0` = Action/NLA pose,
    /// `1` = full Jolt ragdoll) sampled from the entity's AnimData at `time_s`.
    pub fn sample_physics_kinematic_blend(&self, entity_id: &str, time_s: f32) -> f32 {
        let Some(anim) = self.anim_data.get(entity_id) else {
            return 0.0;
        };
        let ctx = motion::SceneEvalContext {
            time_s: time_s as f64,
            ..Default::default()
        };
        match motion::evaluate_anim_data(anim, &self.action_registry, &ctx, time_s.max(0.0)) {
            Ok(out) => out
                .pose
                .channels
                .get("physics_kinematic_blend")
                .map(|v| v.clamp(0.0, 1.0))
                .unwrap_or(0.0),
            Err(_) => 0.0,
        }
    }

    /// K-MAT17: every animatable shader param name bound to this entity via
    /// material F-Curves, legacy keyframes, or `mat:{entity}/{param}` drivers.
    pub fn shader_param_names(&self, entity_id: &str) -> Vec<String> {
        let mut names = std::collections::BTreeSet::new();
        for (ent, param) in self.material_fcurves.keys() {
            if ent == entity_id {
                names.insert(param.clone());
            }
        }
        for (ent, param, _, _) in &self.material_keyframes {
            if ent == entity_id {
                names.insert(param.clone());
            }
        }
        if let Some(anim) = self.anim_data.get(entity_id) {
            for d in &anim.drivers {
                if let Some(rest) = d.target.strip_prefix("mat:") {
                    if let Some((ent, param)) = rest.split_once('/') {
                        if ent == entity_id {
                            names.insert(param.to_ascii_lowercase());
                        }
                    }
                }
            }
        }
        names.into_iter().collect()
    }

    /// K-MAT17: animated shader params at `time_s` from F-Curves + legacy
    /// keyframes (drivers are frame-scoped and merged in `evaluate_at`).
    pub fn sample_shader_params(
        &self,
        entity_id: &str,
        time_s: f32,
    ) -> std::collections::BTreeMap<String, f32> {
        let mut out = std::collections::BTreeMap::new();
        for name in self.shader_param_names(entity_id) {
            if let Some(v) = self.sample_material_param(entity_id, &name, time_s) {
                out.insert(name, v);
            }
        }
        out
    }

    /// K-MAT17: writes animated values into the entity's live material
    /// graph params (scalar params directly; `name_r/g/b` or `name_x/y/z`
    /// component tracks compose Vec3 params) and recompiles the compiled
    /// graph for inline materials. Returns the number of params applied.
    pub fn apply_shader_params_at(
        &mut self,
        entity_id: &str,
        time_s: f32,
    ) -> Result<usize, String> {
        let ent = self
            .entities
            .get(entity_id)
            .ok_or_else(|| format!("[CHECK] apply_shader_params_at: unknown entity '{entity_id}'"))?
            .clone();
        let mat_id = ent
            .material_id
            .ok_or_else(|| format!("[CHECK] apply_shader_params_at: entity '{entity_id}' has no material_id"))?;
        let animated = self.sample_shader_params(entity_id, time_s);
        if animated.is_empty() {
            return Ok(0);
        }
        let lower: std::collections::BTreeMap<String, f32> = animated
            .iter()
            .map(|(k, v)| (k.to_ascii_lowercase(), *v))
            .collect();
        let comp = |lower: &std::collections::BTreeMap<String, f32>, base: &str, idx: usize| -> Option<f32> {
            let suffixes: [&str; 6] = ["_r", "_g", "_b", "_x", "_y", "_z"];
            for s in [suffixes[idx], suffixes[idx + 3]] {
                if let Some(v) = lower.get(&format!("{}{}", base.to_ascii_lowercase(), s)) {
                    return Some(*v);
                }
            }
            None
        };
        let sys = self
            .material_system
            .as_mut()
            .ok_or_else(|| "[CHECK] apply_shader_params_at: scene has no material_system".to_string())?;
        let mref = sys
            .materials
            .get_mut(&mat_id)
            .ok_or_else(|| format!("[CHECK] apply_shader_params_at: unknown material '{mat_id}'"))?;
        let mut applied = 0usize;
        let mut recompile_graph: Option<material::MaterialGraph> = None;
        match mref {
            material::MaterialRef::Inline(graph) => {
                let keys: Vec<String> = graph.params.keys().cloned().collect();
                for key in keys {
                    let cur = graph.params.get(&key).copied();
                    // Scalar params store Scalar; vec3 params store Vec3.
                    let store = match cur {
                        Some(material::ParamValue::Scalar(_)) => {
                            lower.get(&key.to_ascii_lowercase()).copied().map(material::ParamValue::Scalar)
                        }
                        Some(material::ParamValue::Vec3(c)) => {
                            let mut nc = c;
                            let mut any = false;
                            for i in 0..3 {
                                if let Some(v) = comp(&lower, &key, i) {
                                    nc[i] = v;
                                    any = true;
                                }
                            }
                            any.then_some(material::ParamValue::Vec3(nc))
                        }
                        None => None,
                    };
                    if let Some(v) = store {
                        graph.params.insert(key, v);
                        applied += 1;
                    }
                }
                recompile_graph = Some(graph.clone());
            }
            material::MaterialRef::Preset { params, .. } => {
                let keys: Vec<String> = params.keys().cloned().collect();
                for key in keys {
                    let cur = params.get(&key).copied();
                    let store = match cur {
                        Some(material::ParamValue::Scalar(_)) => {
                            lower.get(&key.to_ascii_lowercase()).copied().map(material::ParamValue::Scalar)
                        }
                        Some(material::ParamValue::Vec3(c)) => {
                            let mut nc = c;
                            let mut any = false;
                            for i in 0..3 {
                                if let Some(v) = comp(&lower, &key, i) {
                                    nc[i] = v;
                                    any = true;
                                }
                            }
                            any.then_some(material::ParamValue::Vec3(nc))
                        }
                        None => None,
                    };
                    if let Some(v) = store {
                        params.insert(key, v);
                        applied += 1;
                    }
                }
            }
        }
        if let Some(graph) = recompile_graph {
            let compiled = material::CompiledGraph::compile(&graph, &mat_id)?;
            sys.compiled.insert(mat_id.clone(), compiled);
        }
        if applied > 0 {
            self.datablocks.invalidate_frames();
        }
        Ok(applied)
    }

    pub(crate) fn sample_material_param(
        &self,
        entity_id: &str,
        param: &str,
        time_s: f32,
    ) -> Option<f32> {
        if let Some((keys, spec)) = self
            .material_fcurves
            .get(&(entity_id.to_string(), param.to_ascii_lowercase()))
        {
            return Some(motion::interpolate_keyframes_scalar_ex(keys, time_s.max(0.0), 0.0, spec));
        }
        let mut keys: Vec<(f32, f32)> = self
            .material_keyframes
            .iter()
            .filter(|(e, p, _, _)| e == entity_id && p == param)
            .map(|(_, _, t, v)| (*t, *v))
            .collect();
        if keys.is_empty() {
            return None;
        }
        keys.sort_by(|a, b| a.0.total_cmp(&b.0));
        let t = time_s.max(0.0);
        if t <= keys[0].0 {
            return Some(keys[0].1);
        }
        if t >= keys[keys.len() - 1].0 {
            return Some(keys[keys.len() - 1].1);
        }
        let idx = keys
            .partition_point(|&(kt, _)| kt <= t)
            .saturating_sub(1)
            .min(keys.len().saturating_sub(2));
        let (t0, v0) = keys[idx];
        let (t1, v1) = keys[idx + 1];
        let u = ((t - t0) / (t1 - t0).max(1e-5)).clamp(0.0, 1.0);
        Some(v0 + (v1 - v0) * u)
    }
}
