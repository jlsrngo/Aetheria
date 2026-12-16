//! Construction IR, Forma script, style-pack, and bootstrap constructors.
use super::prelude::*;
use super::*;

impl UnifiedScene {
    /// Builds a [`UnifiedScene`] directly from a semantic [`ConstructionIr`] using `ConstructionPlanner` + `FormaSession`.
    pub fn from_construction_ir(ir: &ConstructionIr) -> Result<Self, String> {
        let (build_res, session) = plan_and_build_session(ir)?;
        let mut comp_lookup: BTreeMap<&str, _> = BTreeMap::new();
        for c in &ir.components {
            comp_lookup.insert(c.id.as_str(), c);
        }

        let mut entities = BTreeMap::new();
        for id in &build_res.build_order {
            let poly = session.get_poly_part(id)?;
            let comp = comp_lookup.get(id.as_str());
            let prov = build_res.conditioning_provenance.get(id).cloned();
            let rev = prov.as_ref().map(|p| p.output_revision).unwrap_or(1);
            let entity = SceneEntity {
                id: id.clone(),
                parent_id: comp.and_then(|c| c.parent.clone()),
                parent_bone: None,
                role: comp.map(|c| c.role.clone()).unwrap_or_default(),
                rig_group: comp.and_then(|c| c.rig_group.clone()),
                material_id: comp.and_then(|c| c.material.clone()),
                forma_part: id.clone(),
                mesh_revision: rev,
                conditioning_provenance: prov,
                bounds: poly_bbox(&poly),
            };
            entities.insert(id.clone(), entity);
        }

        let depsgraph = build_initial_depsgraph(&entities, &session);

        let mut modifier_stacks = BTreeMap::new();
        for c in &ir.components {
            let mut entries = Vec::new();
            for m in &c.modifiers {
                if let crate::construction::ir::ModifierOp::Stack { modifiers } = m {
                    entries.extend(modifiers.iter().cloned());
                }
            }
            if !entries.is_empty() {
                modifier_stacks.insert(
                    c.id.clone(),
                    geometry::modifiers::ModifierStack { modifiers: entries },
                );
            }
        }

        let mut scene = Self {
            object_id: ir.object_id.clone(),
            entities,
            build_order: build_res.build_order.clone(),
            session,
            rig: None,
            motion: None,
            motion_duration_s: 0.0,
            material_system: None,
            baked_materials: BTreeMap::new(),
            compiled_wgsl_materials: BTreeMap::new(),
            construction_result: Some(build_res),
            jolt_world: None,
            jolt_character: None,
            jolt_ragdoll: None,
            jolt_ragdoll_rest_rots: BTreeMap::new(),
            jolt_ground_y: None,
            jolt_origin_xz: [0.0, 0.0],
            cloth_bindings: BTreeMap::new(), point_caches: motion::PointCacheSet::new(), particle_sims: BTreeMap::new(), soft_bodies: BTreeMap::new(), rigid_bodies: BTreeMap::new(), volume_sims: BTreeMap::new(), hair_systems: BTreeMap::new(), hair_params: BTreeMap::new(), geo_node_graphs: BTreeMap::new(),
            active_cloths: BTreeMap::new(),
            last_cloth_time_s: -1.0,
            bone_keyframes: Vec::new(),
            motion_phase_tags: Vec::new(),
            visual_style: VisualStyleSpec::default(),
            style_id: None,
            render_profile: None,
            npr_v3_settings: None,
            face_look: None,
            depsgraph,
            datablocks: DatablockStore::new(),
            modifier_stacks,
            modifier_fcurves: BTreeMap::new(),
            lipsync_rms_track: Vec::new(),
            lipsync_smile_bias: 0.0,
            viseme_track: Vec::new(),
            emitter_specs: Vec::new(),
            material_keyframes: Vec::new(),
            action_registry: BTreeMap::new(),
            anim_data: BTreeMap::new(),
            material_fcurves: BTreeMap::new(),
            camera_fcurves: BTreeMap::new(),
            timeline_markers: Vec::new(),
            view_layers: Vec::new(),
            active_view_layer: None,
            view_layers_full: Vec::new(),
            sequencer: None,
            compositor: None,
            compositor_dag: None,
            compositor_viewport_mode: Default::default(),
            sculpt_sessions: BTreeMap::new(),
            paint_sessions: BTreeMap::new(),
            collections: crate::collection::CollectionTree::default(),
            light_linking: crate::viewlayer::LightLinkingSet::default(),
            grease_pencil_datablocks: BTreeMap::new(),
            gp_parameter_overrides: BTreeMap::new(),
            rig2d_placements: Vec::new(),
            gp_onion_preview: false,
            vse_audio_stack: None,
            vse_audio_sources: BTreeMap::new(),
            audio_speakers: Vec::new(),
        };
        let mod_ids: Vec<String> = scene.modifier_stacks.keys().cloned().collect();
        for id in mod_ids {
            if let Ok(poly) = scene.effective_poly_part(&id) {
                let new_hash = mesh_deterministic_hash(&poly);
                let new_bounds = poly_bbox(&poly);
                let has_uvs = poly_has_uvs(&poly);
                if let Some(ent) = scene.entities.get_mut(&id) {
                    ent.bounds = new_bounds;
                }
                scene.depsgraph.mark_part_geometry_dirty(&id, new_hash);
                if has_uvs {
                    scene.depsgraph.mark_part_uv_clean(&id, new_hash, false);
                }
            }
        }
        Ok(scene)
    }

    /// Builds a [`UnifiedScene`] directly from a Forma-Pipe script (used by the thin
    /// `compositional_kernel` adapter so all 3D evaluation passes through one authoritative runtime).
    pub fn from_forma_script(object_id: &str, forma_script: Option<&str>) -> Result<Self, String> {
        let mut session = FormaSession::new();
        if let Some(script) = forma_script.map(str::trim).filter(|s| !s.is_empty()) {
            let _obs = session.eval_script(geometry::lang::Dialect::Pipe, script, false)?;
        }
        let build_order = session.part_names();
        let mut entities = BTreeMap::new();
        for id in &build_order {
            let poly = session.get_poly_part(id)?;
            entities.insert(
                id.clone(),
                SceneEntity {
                    id: id.clone(),
                    parent_id: None,
                    parent_bone: None,
                    role: "part".to_string(),
                    rig_group: None,
                    material_id: None,
                    forma_part: id.clone(),
                    mesh_revision: 1,
                    conditioning_provenance: None,
                    bounds: poly_bbox(&poly),
                },
            );
        }
        let depsgraph = build_initial_depsgraph(&entities, &session);
        Ok(Self {
            object_id: object_id.to_string(),
            entities,
            build_order,
            session,
            rig: None,
            motion: None,
            motion_duration_s: 0.0,
            material_system: None,
            baked_materials: BTreeMap::new(),
            compiled_wgsl_materials: BTreeMap::new(),
            construction_result: None,
            jolt_world: None,
            jolt_character: None,
            jolt_ragdoll: None,
            jolt_ragdoll_rest_rots: BTreeMap::new(),
            jolt_ground_y: None,
            jolt_origin_xz: [0.0, 0.0],
            cloth_bindings: BTreeMap::new(), point_caches: motion::PointCacheSet::new(), particle_sims: BTreeMap::new(), soft_bodies: BTreeMap::new(), rigid_bodies: BTreeMap::new(), volume_sims: BTreeMap::new(), hair_systems: BTreeMap::new(), hair_params: BTreeMap::new(), geo_node_graphs: BTreeMap::new(),
            active_cloths: BTreeMap::new(),
            last_cloth_time_s: -1.0,
            bone_keyframes: Vec::new(),
            motion_phase_tags: Vec::new(),
            visual_style: VisualStyleSpec::default(),
            style_id: None,
            render_profile: None,
            npr_v3_settings: None,
            face_look: None,
            depsgraph,
            datablocks: DatablockStore::new(),
            modifier_stacks: BTreeMap::new(),
            modifier_fcurves: BTreeMap::new(),
            lipsync_rms_track: Vec::new(),
            lipsync_smile_bias: 0.0,
            viseme_track: Vec::new(),
            emitter_specs: Vec::new(),
            material_keyframes: Vec::new(),
            action_registry: BTreeMap::new(),
            anim_data: BTreeMap::new(),
            material_fcurves: BTreeMap::new(),
            camera_fcurves: BTreeMap::new(),
            timeline_markers: Vec::new(),
            view_layers: Vec::new(),
            active_view_layer: None,
            view_layers_full: Vec::new(),
            sequencer: None,
            compositor: None,
            compositor_dag: None,
            compositor_viewport_mode: Default::default(),
            sculpt_sessions: BTreeMap::new(),
            paint_sessions: BTreeMap::new(),
            collections: crate::collection::CollectionTree::default(),
            light_linking: crate::viewlayer::LightLinkingSet::default(),
            grease_pencil_datablocks: BTreeMap::new(),
            gp_parameter_overrides: BTreeMap::new(),
            rig2d_placements: Vec::new(),
            gp_onion_preview: false,
            vse_audio_stack: None,
            vse_audio_sources: BTreeMap::new(),
            audio_speakers: Vec::new(),
        })
    }

    /// Single authoritative Universal 3D construction & wiring pipeline for ANY object domain
    /// (organic character, layered garment, sculpted prop, creature, vehicle, or hard-surface assembly):
    /// `ConstructionIr -> Forma/Sculta/Loverocks -> Hullyeah -> Rig/BoneDry -> Material/TextureCraft -> Jolt/XPBD`.
    pub fn from_universal_scene(
        ir: &ConstructionIr,
        rig_script: Option<&str>,
        material_doc: Option<&str>,
        style_pack: Option<&StylePackSpec>,
        cloth_parts: &[(String, String)],
        auto_bake_materials: bool,
    ) -> Result<Self, String> {
        let mut scene = Self::from_construction_ir(ir)?;
        if let Some(rs) = rig_script.map(str::trim).filter(|s| !s.is_empty()) {
            scene.set_rig_script(rs)?;
        }
        if let Some(md) = material_doc.map(str::trim).filter(|s| !s.is_empty()) {
            scene.set_material_doc(md)?;
        }
        if let Some(pack) = style_pack {
            scene.apply_resolved_style_pack(pack)?;
        }
        scene.enable_jolt_ground_physics(0.0);
        for (cid, pbone) in cloth_parts {
            if scene.entities.contains_key(cid) {
                let _ = scene.attach_cloth_entity(cid, pbone, 0.20)?;
            }
        }
        if auto_bake_materials && scene.material_system.is_some() {
            let _ = scene.bake_materials()?;
        }
        Ok(scene)
    }

    /// Resolves and applies an embedded style pack ID or workspace `*.style.json` path onto this scene.
    /// Automatically refreshes baked Material Core textures when `face_style` changes.
    pub fn apply_style_pack(
        &mut self,
        style_ref: &str,
        project_root: Option<&std::path::Path>,
    ) -> Result<StylePackSpec, String> {
        let pack = resolve_style_pack(style_ref, project_root)?;
        self.apply_resolved_style_pack(&pack)?;
        if self.material_system.is_some() && pack.face_style.is_some() {
            let _ = self.bake_materials()?;
        }
        Ok(pack)
    }

    pub(crate) fn apply_resolved_style_pack(&mut self, pack: &StylePackSpec) -> Result<(), String> {
        self.style_id = Some(pack.id.clone());
        if let Some(ref prof) = pack.render_profile {
            let rp = match prof.trim().to_ascii_lowercase().as_str() {
                "npr_v3" | "nprv3" | "v3" => RenderProfile::NprV3,
                "legacy" => RenderProfile::Legacy,
                _ => RenderProfile::NprV2,
            };
            self.render_profile = Some(rp);
        }
        if pack.npr_v3_settings.is_some() {
            self.npr_v3_settings = pack.npr_v3_settings.clone();
        }
        if let Some(ref npr) = pack.npr_v3_settings {
            if let Some(ink) = npr.parsed_outline_ink_rgb() {
                self.visual_style.outline_color = [ink[0], ink[1], ink[2], 1.0];
            }
            if let Some(rim) = npr.rim_strength {
                self.visual_style.rim_strength = rim;
            }
        }
        let prev_style_hash = self.compute_style_bake_hash();
        if let Some(ref fs) = pack.face_style {
            self.face_look = Some(fs.to_face_look());
        }
        // Optional material-style lookup in `character_style.json` (explicit reference must exist)
        if let Some(ref ms) = pack.material_style {
            let entry = crate::character_style::resolve_style_entry(Some(ms))?;
            self.visual_style.background_color = entry.bg;
            if let Some(cloth) = entry.materials.get("cloth") {
                self.visual_style.shade_toony = cloth.toony;
                self.visual_style.shade_shift = cloth.shift;
            }
        } else if let Ok(entry) = crate::character_style::resolve_style_entry(Some(&pack.id)) {
            self.visual_style.background_color = entry.bg;
            if let Some(cloth) = entry.materials.get("cloth") {
                self.visual_style.shade_toony = cloth.toony;
                self.visual_style.shade_shift = cloth.shift;
            }
        } else if pack.stage_preset.as_deref() == Some("studio_putih") {
            self.visual_style.background_color = [0.98, 0.97, 0.95, 1.0];
        }
        let face_changed = self.compute_style_bake_hash() != prev_style_hash;
        self.depsgraph.mark_style_dirty(face_changed);
        if face_changed {
            self.datablocks.clear_materials();
        }
        Ok(())
    }

    /// Builds the isolated 17-part articulated humanoid test/benchmark/demo fixture (`AT-01..AT-12`)
    /// via [`crate::demo_fixtures::build_canonical_humanoid_fixture`].
    ///
    /// NOTE: Test/benchmark/opt-in demo helper only — NEVER called as a production fallback.
    pub fn build_canonical_humanoid(object_id: &str) -> Result<Self, String> {
        crate::demo_fixtures::build_canonical_humanoid_fixture(object_id)
    }

    /// Same isolated Universal 17-part [`ConstructionIr`] test/benchmark/demo fixture with an
    /// optional data-driven [`StylePackSpec`].
    pub fn build_canonical_humanoid_with_style(
        object_id: &str,
        style_ref: Option<&str>,
        project_root: Option<&std::path::Path>,
    ) -> Result<Self, String> {
        crate::demo_fixtures::build_canonical_humanoid_fixture_with_style(
            object_id,
            style_ref,
            project_root,
        )
    }

    /// Builds a full [`UnifiedScene`] from ANY domain-agnostic [`ConstructionIr`] (humanoid or arbitrary
    /// creature/prop), automatically generating a proportional `RigSystem`, binding every entity mesh,
    /// synthesizing a Material Core document when `material_doc_json` is omitted, enabling Jolt ground
    /// physics at the scene floor, and attaching XPBD cloth to any cloth/cloak/cape/skirt parts.
    pub fn from_construction_ir_with_auto_rig_and_materials(
        ir: &ConstructionIr,
        material_doc_json: Option<&str>,
    ) -> Result<Self, String> {
        let mut scene = Self::from_construction_ir(ir)?;
        let meshes = scene.collect_poly_meshes()?;

        // Compute overall scene bounds
        let mut min_z = f64::INFINITY;
        let mut max_z = f64::NEG_INFINITY;
        for ent in scene.entities.values() {
            min_z = min_z.min(ent.bounds.0[2]);
            max_z = max_z.max(ent.bounds.1[2]);
        }
        if !min_z.is_finite() {
            min_z = 0.0;
            max_z = 1.75;
        }
        let h = (max_z - min_z).max(0.4) as f32;
        let z0 = min_z as f32;

        // Detect whether components target standard humanoid rig groups
        const HUMANOID_BONES: &[&str] = &[
            "root",
            "pelvis",
            "spine",
            "chest",
            "neck",
            "head",
            "shoulder_l",
            "arm_l",
            "shoulder_r",
            "arm_r",
            "thigh_l",
            "shin_l",
            "foot_l",
            "thigh_r",
            "shin_r",
            "foot_r",
        ];
        let uses_humanoid_groups = scene.entities.values().any(|e| {
            e.rig_group
                .as_deref()
                .is_some_and(|g| HUMANOID_BONES.contains(&g))
        });

        let mut rig = RigSystem::new();
        if uses_humanoid_groups {
            let s = h / 1.76;
            let z = |v: f32| z0 + v * s;
            let add_b =
                |rig: &mut RigSystem, id: &str, parent: Option<&str>, hd: Vec3, tl: Vec3| {
                    let _ = rig.skeleton.add_bone(rigging::RigBone::new(
                        id,
                        parent.map(ToString::to_string),
                        hd,
                        tl,
                    ));
                };
            add_b(
                &mut rig,
                "root",
                None,
                Vec3::new(0.0, 0.0, z(0.0)),
                Vec3::new(0.0, 0.0, z(0.86)),
            );
            add_b(
                &mut rig,
                "pelvis",
                Some("root"),
                Vec3::new(0.0, 0.0, z(0.86)),
                Vec3::new(0.0, 0.0, z(0.98)),
            );
            add_b(
                &mut rig,
                "spine",
                Some("pelvis"),
                Vec3::new(0.0, 0.0, z(0.98)),
                Vec3::new(0.0, 0.0, z(1.18)),
            );
            add_b(
                &mut rig,
                "chest",
                Some("spine"),
                Vec3::new(0.0, 0.0, z(1.18)),
                Vec3::new(0.0, 0.0, z(1.41)),
            );
            add_b(
                &mut rig,
                "neck",
                Some("chest"),
                Vec3::new(0.0, 0.0, z(1.41)),
                Vec3::new(0.0, 0.0, z(1.52)),
            );
            add_b(
                &mut rig,
                "head",
                Some("neck"),
                Vec3::new(0.0, 0.0, z(1.52)),
                Vec3::new(0.0, 0.0, z(1.76)),
            );
            add_b(
                &mut rig,
                "eye_l",
                Some("head"),
                Vec3::new(-0.036 * s, 0.098 * s, z(1.64)),
                Vec3::new(-0.036 * s, 0.138 * s, z(1.64)),
            );
            add_b(
                &mut rig,
                "eye_r",
                Some("head"),
                Vec3::new(0.036 * s, 0.098 * s, z(1.64)),
                Vec3::new(0.036 * s, 0.138 * s, z(1.64)),
            );
            add_b(
                &mut rig,
                "jaw",
                Some("head"),
                Vec3::new(0.0, 0.05 * s, z(1.56)),
                Vec3::new(0.0, 0.11 * s, z(1.55)),
            );
            add_b(
                &mut rig,
                "shoulder_l",
                Some("chest"),
                Vec3::new(0.0, 0.0, z(1.38)),
                Vec3::new(-0.22 * s, 0.0, z(1.38)),
            );
            add_b(
                &mut rig,
                "arm_l",
                Some("shoulder_l"),
                Vec3::new(-0.26 * s, 0.0, z(1.38)),
                Vec3::new(-0.26 * s, 0.0, z(0.84)),
            );
            add_b(
                &mut rig,
                "shoulder_r",
                Some("chest"),
                Vec3::new(0.0, 0.0, z(1.38)),
                Vec3::new(0.22 * s, 0.0, z(1.38)),
            );
            add_b(
                &mut rig,
                "arm_r",
                Some("shoulder_r"),
                Vec3::new(0.26 * s, 0.0, z(1.38)),
                Vec3::new(0.26 * s, 0.0, z(0.84)),
            );
            add_b(
                &mut rig,
                "thigh_l",
                Some("pelvis"),
                Vec3::new(-0.11 * s, 0.0, z(0.86)),
                Vec3::new(-0.11 * s, 0.0, z(0.45)),
            );
            add_b(
                &mut rig,
                "shin_l",
                Some("thigh_l"),
                Vec3::new(-0.11 * s, 0.0, z(0.45)),
                Vec3::new(-0.11 * s, 0.0, z(0.08)),
            );
            add_b(
                &mut rig,
                "foot_l",
                Some("shin_l"),
                Vec3::new(-0.11 * s, 0.0, z(0.08)),
                Vec3::new(-0.11 * s, 0.12 * s, z(0.02)),
            );
            add_b(
                &mut rig,
                "thigh_r",
                Some("pelvis"),
                Vec3::new(0.11 * s, 0.0, z(0.86)),
                Vec3::new(0.11 * s, 0.0, z(0.45)),
            );
            add_b(
                &mut rig,
                "shin_r",
                Some("thigh_r"),
                Vec3::new(0.11 * s, 0.0, z(0.45)),
                Vec3::new(0.11 * s, 0.0, z(0.08)),
            );
            add_b(
                &mut rig,
                "foot_r",
                Some("shin_r"),
                Vec3::new(0.11 * s, 0.0, z(0.08)),
                Vec3::new(0.11 * s, 0.12 * s, z(0.02)),
            );

            for id in &scene.build_order {
                let Some(poly) = meshes.get(id) else { continue };
                let rg = scene
                    .entities
                    .get(id)
                    .and_then(|e| e.rig_group.as_deref())
                    .unwrap_or("chest");
                let bind_organic = |bones: &[String]| -> Result<rigging::SkinBinding, String> {
                    bind_forma_mesh_geodesic_voxel(id, poly, &rig.skeleton, Some(bones), 24, 2.0)
                        .or_else(|_| {
                            bind_forma_mesh_auto(id, poly, &rig.skeleton, Some(bones), 2.0)
                        })
                };
                let binding = match rg {
                    "chest" | "torso" => {
                        bind_organic(&["pelvis".into(), "spine".into(), "chest".into()])?
                    }
                    "pelvis" => {
                        bind_organic(&["pelvis".into(), "thigh_l".into(), "thigh_r".into()])?
                    }
                    "thigh_l" | "shin_l" => bind_organic(&["thigh_l".into(), "shin_l".into()])?,
                    "thigh_r" | "shin_r" => bind_organic(&["thigh_r".into(), "shin_r".into()])?,
                    "arm_l" | "shoulder_l" => bind_organic(&["shoulder_l".into(), "arm_l".into()])?,
                    "arm_r" | "shoulder_r" => bind_organic(&["shoulder_r".into(), "arm_r".into()])?,
                    other if rig.skeleton.bones.contains_key(other) => {
                        bind_forma_mesh_rigid(id, poly, &rig.skeleton, other)?
                    }
                    _ => bind_forma_mesh_rigid(id, poly, &rig.skeleton, "chest")?,
                };
                rig.bindings.insert(id.clone(), binding);
            }
        } else {
            // Domain-agnostic arbitrary skeletal hierarchy synthesized from entity bounds & parent links.
            let _ = rig.skeleton.add_bone(rigging::RigBone::new(
                "root",
                None,
                Vec3::new(0.0, 0.0, z0),
                Vec3::new(0.0, 0.0, z0 + (h * 0.25).max(0.1)),
            ));
            for id in &scene.build_order {
                let Some(ent) = scene.entities.get(id) else {
                    continue;
                };
                let parent_bone = ent
                    .parent_id
                    .as_deref()
                    .filter(|pid| rig.skeleton.bones.contains_key(*pid))
                    .unwrap_or("root");
                let mn = ent.bounds.0;
                let mx = ent.bounds.1;
                let cx = ((mn[0] + mx[0]) * 0.5) as f32;
                let cy = ((mn[1] + mx[1]) * 0.5) as f32;
                let head = Vec3::new(cx, cy, mn[2] as f32);
                let mut tail = Vec3::new(cx, cy, mx[2] as f32);
                if (tail - head).length() < 0.04 {
                    tail = head + Vec3::new(0.0, 0.0, 0.12);
                }
                let _ = rig.skeleton.add_bone(rigging::RigBone::new(
                    id.clone(),
                    Some(parent_bone.to_string()),
                    head,
                    tail,
                ));
                if let Some(poly) = meshes.get(id) {
                    let b = bind_forma_mesh_rigid(id, poly, &rig.skeleton, id)?;
                    rig.bindings.insert(id.clone(), b);
                }
            }
        }
        scene.rig = Some(rig);
        scene.depsgraph.mark_rig_dirty();
        scene.depsgraph.mark_all_rig_clean();
        scene.datablocks.invalidate_frames();

        // Synthesize or apply Material Core PBR document
        if let Some(doc_str) = material_doc_json {
            scene.set_material_doc(doc_str)?;
        } else {
            let mut mat_entries = serde_json::Map::new();
            for (mname, spec) in &ir.materials {
                let preset = if spec.metallic > 0.55 {
                    "anisotropic_alloy"
                } else if mname.contains("skin") || mname.contains("face") {
                    "matte_subsurface"
                } else if mname.contains("hair") {
                    "anisotropic_fiber"
                } else if mname.contains("cloak")
                    || mname.contains("cape")
                    || mname.contains("cloth")
                {
                    "draped_weave"
                } else if mname.contains("shoe")
                    || mname.contains("leather")
                    || mname.contains("boot")
                {
                    "pebbled_hide"
                } else if mname.contains("wood")
                    || mname.contains("timber")
                    || mname.contains("bark")
                    || mname.contains("oak")
                {
                    "ringed_grain"
                } else if mname.contains("eye")
                    || mname.contains("gem")
                    || mname.contains("crystal")
                    || mname.contains("stone")
                    || mname.contains("rock")
                    || mname.contains("obsidian")
                    || mname.contains("marble")
                    || mname.contains("granite")
                    || mname.contains("slate")
                    || mname.contains("concrete")
                {
                    "veined_mineral"
                } else {
                    "woven_plain"
                };
                mat_entries.insert(
                    format!("m_{mname}"),
                    serde_json::json!({
                        "preset": preset,
                        "params": {
                            "base_color": [spec.color[0] as f32, spec.color[1] as f32, spec.color[2] as f32]
                        }
                    }),
                );
            }
            if mat_entries.is_empty() {
                mat_entries.insert(
                    "m_default".into(),
                    serde_json::json!({
                        "preset": "woven_plain",
                        "params": { "base_color": [0.72, 0.74, 0.78] }
                    }),
                );
            }
            let mut bindings = Vec::new();
            for id in &scene.build_order {
                let mkey = scene
                    .entities
                    .get(id)
                    .and_then(|e| e.material_id.as_deref())
                    .map(|m| format!("m_{m}"))
                    .filter(|k| mat_entries.contains_key(k))
                    .unwrap_or_else(|| {
                        mat_entries
                            .keys()
                            .next()
                            .cloned()
                            .unwrap_or_else(|| "m_default".into())
                    });
                bindings.push(serde_json::json!({
                    "select": { "part": id },
                    "material": mkey
                }));
            }
            let auto_mat_doc = serde_json::json!({
                "version": 1,
                "materials": mat_entries,
                "bindings": bindings
            });
            scene.set_material_doc(&auto_mat_doc.to_string())?;
        }

        scene.enable_jolt_ground_physics(z0);

        // Auto-attach cloth entities for any cloth/cloak/cape/skirt roles
        let cloth_candidates: Vec<(String, String)> = scene
            .entities
            .values()
            .filter(|e| {
                let r = e.role.to_ascii_lowercase();
                let id_l = e.id.to_ascii_lowercase();
                r.contains("cloth")
                    || r.contains("cloak")
                    || r.contains("cape")
                    || r.contains("skirt")
                    || id_l.contains("cloak")
                    || id_l.contains("cape")
            })
            .map(|e| {
                let pbone = e
                    .rig_group
                    .clone()
                    .filter(|g| {
                        scene
                            .rig
                            .as_ref()
                            .is_some_and(|r| r.skeleton.bones.contains_key(g))
                    })
                    .unwrap_or_else(|| "chest".to_string());
                (e.id.clone(), pbone)
            })
            .collect();
        for (cid, pbone) in cloth_candidates {
            let _ = scene.attach_cloth_entity(&cid, &pbone, 0.20)?;
        }
        if scene.material_system.is_some() {
            let _ = scene.bake_materials()?;
        }

        Ok(scene)
    }
}
