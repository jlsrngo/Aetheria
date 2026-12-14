//! glTF export and render/video backend entry points.
use super::prelude::*;
use super::*;

impl UnifiedScene {
    /// Exports the scene as glTF 2.0 `.glb` bytes, embedding baked Material Core PBR textures
    /// (`albedo`, `orm`, `normal`, `emissive`) AND sampled keyframe animation tracks from `SimulationWorld`.
    pub fn export_glb_bytes(&self) -> Result<Vec<u8>, String> {
        if let Some(ref rig) = self.rig {
            if !rig.bindings.is_empty() {
                let meshes = self.collect_poly_meshes()?;
                let baked_only: BTreeMap<String, BakedMaterialMaps> = self
                    .baked_materials
                    .iter()
                    .map(|(k, (maps, _))| (k.clone(), maps.clone()))
                    .collect();
                let baked_ref = (!baked_only.is_empty()).then_some(&baked_only);

                // Sample SimulationWorld animation tracks at ~15Hz (max 90 keyframes) in glTF Y-up space.
                let clip_opt = self.motion.as_ref().and_then(|world| {
                    let dur = self.motion_duration_s.max(0.1);
                    let n_keys = ((dur * 15.0).ceil() as usize).clamp(3, 90);
                    let mut times = Vec::with_capacity(n_keys);
                    for i in 0..n_keys {
                        times.push(dur * (i as f32) / ((n_keys - 1) as f32));
                    }
                    let c_z2y = glam::Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
                    let c_inv = c_z2y.inverse();
                    let head_yup = |id: &str| -> Vec3 {
                        let h = rig.skeleton.bones[id].head;
                        Vec3::from_array(z_up_to_y_up(geometry::core::math::Vec3::new(
                            h.x as f64, h.y as f64, h.z as f64,
                        )))
                    };

                    let mut bone_rotations: BTreeMap<String, Vec<[f32; 4]>> = BTreeMap::new();
                    let mut bone_translations: BTreeMap<String, Vec<[f32; 3]>> = BTreeMap::new();
                    let bone_names: Vec<String> = rig.skeleton.bones.keys().cloned().collect();

                    for &t in &times {
                        let mut pose_map = world
                            .sample_interpolated(t)
                            .map(|snap| SimulationWorld::snapshot_to_pose_map(&snap))
                            .unwrap_or_default();
                        let kf_ov = self.sample_bone_keyframe_overrides(t);
                        for (bn, (dp, dq)) in kf_ov {
                            let entry = pose_map
                                .entry(bn)
                                .or_insert((Vec3::ZERO, glam::Quat::IDENTITY));
                            entry.0 += dp;
                            entry.1 = (entry.1 * dq).normalize();
                        }
                        for bname in &bone_names {
                            let Some((pos_z, rot_z)) = pose_map.get(bname) else {
                                continue;
                            };
                            let q_yup = (c_z2y * rot_z.normalize() * c_inv).normalize();
                            bone_rotations
                                .entry(bname.clone())
                                .or_default()
                                .push([q_yup.x, q_yup.y, q_yup.z, q_yup.w]);

                            let bone = &rig.skeleton.bones[bname];
                            let rest_local = if let Some(ref pid) = bone.parent {
                                head_yup(bname) - head_yup(pid)
                            } else {
                                head_yup(bname)
                            };
                            let d_yup =
                                Vec3::from_array(z_up_to_y_up(geometry::core::math::Vec3::new(
                                    pos_z.x as f64,
                                    pos_z.y as f64,
                                    pos_z.z as f64,
                                )));
                            let final_t = rest_local + d_yup;
                            bone_translations
                                .entry(bname.clone())
                                .or_default()
                                .push(final_t.to_array());
                        }
                    }

                    bone_rotations.retain(|_, v| v.len() == times.len());
                    bone_translations.retain(|_, v| v.len() == times.len());
                    if bone_rotations.is_empty() && bone_translations.is_empty() {
                        None
                    } else {
                        Some(RigGlbAnimationClip {
                            name: format!("{}_action", self.object_id),
                            times,
                            bone_rotations,
                            bone_translations,
                        })
                    }
                });

                return export_arbitrary_rig_glb_with_materials_and_animation(
                    &meshes,
                    rig,
                    baked_ref,
                    clip_opt.as_ref(),
                );
            }
        }
        self.session.export_scene_glb_bytes()
    }

    /// Exports the evaluated deformed scene at `time_s` as glTF 2.0 `.glb` bytes with embedded
    /// Material Core PBR textures for offline backends (`JolteonCpu`) and posed exports.
    pub fn export_evaluated_frame_glb_bytes(&self, time_s: f32) -> Result<Vec<u8>, String> {
        let frame = self.evaluate_at(time_s)?;
        let mut glb_parts: Vec<EvaluatedGlbPart<'_>> = Vec::with_capacity(self.build_order.len());
        for id in &self.build_order {
            let Some(part) = frame.parts.get(id) else {
                continue;
            };
            let baked_maps = self.baked_materials.get(id).map(|(m, _)| m);
            glb_parts.push(EvaluatedGlbPart {
                name: id.clone(),
                mesh: &part.mesh_data,
                base_color: part.base_color,
                metallic: part.metallic,
                roughness: part.roughness,
                emissive: part.emissive,
                baked_maps,
            });
        }
        export_evaluated_parts_glb_bytes(&glb_parts)
    }

    /// Renders the scene at `time_s` using the selected [`RenderBackend`] (`AetheriaWgpu` or `JolteonCpu`),
    /// applying [`UnifiedScene::compositor`] if configured.
    pub fn render_frame_with_backend(
        &self,
        backend: RenderBackend,
        renderer: Option<&mut RigRenderer>,
        width: u32,
        height: u32,
        camera: &Camera3D,
        time_s: f32,
        clear_color: [f32; 4],
        light_dir: Vec3,
    ) -> Result<(EvaluatedSceneFrame, Vec<u8>, Option<String>), String> {
        self.render_frame_with_backend_ex(
            backend,
            renderer,
            width,
            height,
            camera,
            time_s,
            clear_color,
            light_dir,
            &OfflineRenderOptions::default(),
        )
    }

    /// K-REN23: backend render with explicit offline (JolteonCpu) options.
    #[allow(clippy::too_many_arguments)]
    pub fn render_frame_with_backend_ex(
        &self,
        backend: RenderBackend,
        renderer: Option<&mut RigRenderer>,
        width: u32,
        height: u32,
        camera: &Camera3D,
        time_s: f32,
        clear_color: [f32; 4],
        light_dir: Vec3,
        offline_options: &OfflineRenderOptions,
    ) -> Result<(EvaluatedSceneFrame, Vec<u8>, Option<String>), String> {
        let (frame, mut rgba, summary) = self.render_frame_with_backend_raw_ex(
            backend,
            renderer,
            width,
            height,
            camera,
            time_s,
            clear_color,
            light_dir,
            offline_options,
        )?;
        if let Some(ref comp) = self.compositor {
            comp.apply_rgba8(width, height, &mut rgba)?;
        }
        // K-CMP1.4: branching DAG after the legacy pass chain, gated by the
        // viewport mode (Disabled skips previews; final video export uses
        // the raw path and always composites).
        if self.compositor_viewport_mode != crate::compositor::ViewportCompositorMode::Disabled {
            if let Some(ref dag) = self.compositor_dag {
                dag.apply_to_rgba8(
                    width,
                    height,
                    &mut rgba,
                    crate::compositor::DagEvalBackend::Cpu,
                )?;
            }
        }
        Ok((frame, rgba, summary))
    }

    /// Raw pre-compositor frame render used by `video_export` so multi-shot cross-dissolves
    /// are composited once on the final mixed RGBA frame.
    pub fn render_frame_with_backend_raw(
        &self,
        backend: RenderBackend,
        renderer: Option<&mut RigRenderer>,
        width: u32,
        height: u32,
        camera: &Camera3D,
        time_s: f32,
        clear_color: [f32; 4],
        light_dir: Vec3,
    ) -> Result<(EvaluatedSceneFrame, Vec<u8>, Option<String>), String> {
        self.render_frame_with_backend_raw_ex(
            backend,
            renderer,
            width,
            height,
            camera,
            time_s,
            clear_color,
            light_dir,
            &OfflineRenderOptions::default(),
        )
    }

    /// K-REN23 raw variant with explicit offline options.
    #[allow(clippy::too_many_arguments)]
    pub fn render_frame_with_backend_raw_ex(
        &self,
        backend: RenderBackend,
        renderer: Option<&mut RigRenderer>,
        width: u32,
        height: u32,
        camera: &Camera3D,
        time_s: f32,
        clear_color: [f32; 4],
        light_dir: Vec3,
        offline_options: &OfflineRenderOptions,
    ) -> Result<(EvaluatedSceneFrame, Vec<u8>, Option<String>), String> {
        match backend {
            RenderBackend::AetheriaWgpu => {
                let r = renderer.ok_or_else(|| {
                    "[CHECK] render_frame_with_backend: AetheriaWgpu requires RigRenderer"
                        .to_string()
                })?;
                let (frame, rgba) = self.render_frame_rgba(
                    r,
                    width,
                    height,
                    camera,
                    time_s,
                    clear_color,
                    light_dir,
                )?;
                Ok((frame, rgba, None))
            }
            RenderBackend::JolteonCpu { path_traced, spp } => {
                let frame = self.evaluate_at(time_s)?;
                let direct_parts: Vec<DirectJolteonPart<'_>> = self
                    .build_order
                    .iter()
                    .filter_map(|id| {
                        let part = frame.parts.get(id)?;
                        let baked_maps = self.baked_materials.get(id).map(|(maps, _)| maps);
                        Some(DirectJolteonPart {
                            name: id.as_str(),
                            mesh: &part.mesh_data,
                            base_color: part.base_color,
                            metallic: part.metallic,
                            roughness: part.roughness,
                            emissive: part.emissive,
                            baked_maps,
                            lobes: None,
                        })
                    })
                    .collect();
                let transparent_bg = clear_color[3] < 0.5;
                // K-REN1: forward the key light direction as a physical Sun and
                // any camera DoF params evaluated into the frame (K-MOT10).
                let mut offline_opts = offline_options.clone();
                let ld = light_dir.normalize_or_zero();
                if ld.length_squared() > 1e-6 && ld.is_finite() {
                    // Y-up direction toward the light -> Jolteon Z-up (x, z, -y).
                    let to_sun = render_cpu::ir::Vec3::new(ld.x, ld.z, -ld.y).normalize();
                    offline_opts.lights.push(render_cpu::ir::Light::sun(
                        "key_sun",
                        to_sun,
                        render_cpu::ir::Vec3::new(1.0, 1.0, 1.0),
                        2.5,
                        0.5,
                    ));
                }
                let cam_fstop = frame
                    .camera_params
                    .iter()
                    .find(|(k, _)| k.ends_with("/f_stop"))
                    .map(|(k, v)| (k.trim_end_matches("/f_stop").to_string(), *v));
                if offline_opts.dof.is_none() {
                  if let Some((prefix, fstop)) = cam_fstop {
                    let focus = frame
                        .camera_params
                        .get(&format!("{prefix}/focus_distance"))
                        .copied()
                        .unwrap_or(5.0);
                    offline_opts.dof = Some(OfflineDof {
                        f_stop: fstop as f32,
                        focus_distance: focus as f32,
                        aperture_blades: 0,
                        aperture_rotation: 0.0,
                        aperture_ratio: 1.0,
                    });
                  }
                }
                // K-REN22: active layer samples override wins over backend spp.
                let spp = self
                    .active_view_layer_spec()
                    .and_then(|l| l.samples_override)
                    .unwrap_or(spp);
                let mut out = render_parts_direct_offline_cpu_ex(
                    &direct_parts,
                    width,
                    height,
                    path_traced,
                    spp,
                    Some(camera),
                    transparent_bg,
                    &offline_opts,
                )?;
                if !frame.gp_strokes.is_empty() {
                    let mut gp_styles: std::collections::BTreeMap<
                        String,
                        crate::grease_pencil::GpMaterialStyle,
                    > = std::collections::BTreeMap::new();
                    let mut gp_onion: std::collections::BTreeMap<
                        String,
                        crate::grease_pencil::GpOnionSettings,
                    > = std::collections::BTreeMap::new();
                    for datablock in self.grease_pencil_datablocks.values() {
                        for (name, style) in &datablock.material_styles {
                            gp_styles.entry(name.clone()).or_insert(*style);
                        }
                        gp_onion.insert(datablock.name.clone(), datablock.onion.clone());
                    }
                    let mut raw_cpu_layers: Vec<(bool, render_cpu::cpu::gp::CpuGpLayer)> = Vec::new();
                    let mut start = 0usize;
                    while start < frame.gp_strokes.len() {
                        let db = &frame.gp_strokes[start].datablock;
                        let li = frame.gp_strokes[start].layer_index;
                        let mut end = start + 1;
                        while end < frame.gp_strokes.len()
                            && &frame.gp_strokes[end].datablock == db
                            && frame.gp_strokes[end].layer_index == li
                            && frame.gp_strokes[end].onion_fade == frame.gp_strokes[start].onion_fade
                            && frame.gp_strokes[end].onion_before == frame.gp_strokes[start].onion_before
                        {
                            end += 1;
                        }
                        let slice = &frame.gp_strokes[start..end];
                        if slice[0].layer_visible {
                            let is_onion = slice[0].onion_fade.is_some();
                            let segs = crate::grease_pencil::evaluated_gp_segments(
                                slice,
                                &gp_styles,
                                &gp_onion,
                            );
                            let fills = crate::grease_pencil::evaluated_gp_fill_vertices(
                                slice,
                                &gp_styles,
                                &gp_onion,
                            );
                            let blend_mode = if is_onion {
                                render_cpu::cpu::gp::CpuGpBlendMode::Regular
                            } else {
                                match slice[0].blend_mode {
                                    crate::grease_pencil::GpBlendMode::None => {
                                        render_cpu::cpu::gp::CpuGpBlendMode::Regular
                                    }
                                    crate::grease_pencil::GpBlendMode::Divide => {
                                        render_cpu::cpu::gp::CpuGpBlendMode::Divide
                                    }
                                    crate::grease_pencil::GpBlendMode::Multiply => {
                                        render_cpu::cpu::gp::CpuGpBlendMode::Multiply
                                    }
                                    crate::grease_pencil::GpBlendMode::Add => {
                                        render_cpu::cpu::gp::CpuGpBlendMode::Add
                                    }
                                    crate::grease_pencil::GpBlendMode::Subtract => {
                                        render_cpu::cpu::gp::CpuGpBlendMode::Subtract
                                    }
                                    crate::grease_pencil::GpBlendMode::HardLight => {
                                        render_cpu::cpu::gp::CpuGpBlendMode::HardLight
                                    }
                                }
                            };
                            let cpu_segs = segs
                                .into_iter()
                                .map(|s| {
                                    let is_dot = (s.flags
                                        & render_gpu::gp_strokes::GP_STROKE_ALIGNMENT)
                                        != 0;
                                    let a = [s.p1[0], s.p1[1], s.p1[2]];
                                    let b = if is_dot { a } else { [s.p2[0], s.p2[1], s.p2[2]] };
                                    let radius_a = s.p1[3].abs() * 0.5;
                                    let radius_b = if is_dot {
                                        radius_a
                                    } else {
                                        s.p2[3].abs() * 0.5
                                    };
                                    render_cpu::cpu::gp::CpuGpStrokeSegment {
                                        a,
                                        b,
                                        color_a: [
                                            s.col1[0],
                                            s.col1[1],
                                            s.col1[2],
                                            s.col1[3] * s.strength[0].abs(),
                                        ],
                                        color_b: [
                                            s.col2[0],
                                            s.col2[1],
                                            s.col2[2],
                                            s.col2[3] * s.strength[1].abs(),
                                        ],
                                        radius_a,
                                        radius_b,
                                        holdout: (s.flags & render_gpu::gp_strokes::GP_STROKE_HOLDOUT) != 0,
                                    }
                                })
                                .collect();
                            let cpu_fills = fills
                                .chunks_exact(3)
                                .map(|tri| render_cpu::cpu::gp::CpuGpFillTriangle {
                                    p0: [tri[0].pos[0], tri[0].pos[1], tri[0].pos[2]],
                                    p1: [tri[1].pos[0], tri[1].pos[1], tri[1].pos[2]],
                                    p2: [tri[2].pos[0], tri[2].pos[1], tri[2].pos[2]],
                                    color: tri[0].color,
                                    holdout: (tri[0].normal_flags[3] as u32
                                        & render_gpu::gp_strokes::GP_FILL_HOLDOUT)
                                        != 0,
                                })
                                .collect();
                            raw_cpu_layers.push((
                                is_onion,
                                render_cpu::cpu::gp::CpuGpLayer {
                                    opacity: 1.0,
                                    blend_mode,
                                    fills: cpu_fills,
                                    segments: cpu_segs,
                                },
                            ));
                        }
                        start = end;
                    }
                    raw_cpu_layers.sort_by_key(|(is_onion, _)| if *is_onion { 0 } else { 1 });
                    let cpu_layers: Vec<_> = raw_cpu_layers.into_iter().map(|(_, l)| l).collect();
                    let aspect = (width as f32 / height.max(1) as f32).max(0.1);
                    render_cpu::cpu::gp::rasterize_gp_layers_rgba(
                        &mut out.rgba8,
                        width,
                        height,
                        camera.view_proj(aspect).to_cols_array_2d(),
                        camera.proj_11(aspect),
                        None,
                        &cpu_layers,
                    );
                }
                if out.audit.nan_count > 0 {
                    return Err(format!(
                        "[CHECK] JolteonCpu render produced {} NaN pixels",
                        out.audit.nan_count
                    ));
                }
                Ok((frame, out.rgba8, Some(out.summary)))
            }
        }
    }

    /// Uploads evaluated GP strokes/fills/lights to the renderer
    /// (shared by full-frame and GP-AOV renders, kernel D8).
    fn upload_evaluated_gp(
        &self,
        renderer: &mut RigRenderer,
        frame: &EvaluatedSceneFrame,
        light_dir: Vec3,
    ) -> Result<(), String> {
        // K-GP1/K-GP6 bridge: upload evaluated GP grouped per
        // (datablock, layer) with the layer blend; stale slots cleared.
        // B1: merged material styles across GP datablocks (first wins).
        let mut gp_styles: std::collections::BTreeMap<
            String,
            crate::grease_pencil::GpMaterialStyle,
        > = std::collections::BTreeMap::new();
        for datablock in self.grease_pencil_datablocks.values() {
            for (name, style) in &datablock.material_styles {
                gp_styles.entry(name.clone()).or_insert(*style);
            }
        }
        const GP_LAYER_KEY_BASE: u64 = 999_920;
        // Group consecutive evaluated strokes per (datablock, layer).
        struct GpGroup {
            datablock: String,
            layer_name: String,
            range: (usize, usize),
        }
        let mut groups: Vec<GpGroup> = Vec::new();
        {
            let mut start = 0usize;
            while start < frame.gp_strokes.len() {
                let db = frame.gp_strokes[start].datablock.clone();
                let li = frame.gp_strokes[start].layer_index;
                let mut end = start + 1;
                while end < frame.gp_strokes.len()
                    && frame.gp_strokes[end].datablock == db
                    && frame.gp_strokes[end].layer_index == li
                    && frame.gp_strokes[end].onion_fade == frame.gp_strokes[start].onion_fade
                    && frame.gp_strokes[end].onion_before == frame.gp_strokes[start].onion_before
                {
                    end += 1;
                }
                let layer_name = self
                    .grease_pencil_datablocks
                    .get(&db)
                    .and_then(|d| d.layers.get(li))
                    .map(|l| l.name.clone())
                    .unwrap_or_default();
                groups.push(GpGroup {
                    datablock: db,
                    layer_name,
                    range: (start, end),
                });
                start = end;
            }
        }
        // K-GP17: onion settings by datablock for ghost tinting.
        let mut gp_onion: std::collections::BTreeMap<
            String,
            crate::grease_pencil::GpOnionSettings,
        > = std::collections::BTreeMap::new();
        for datablock in self.grease_pencil_datablocks.values() {
            gp_onion.insert(datablock.name.clone(), datablock.onion.clone());
        }
        // Upload order: onion ghost groups first (under current frame),
        // then normal groups in evaluation order.
        let mut upload_order: Vec<usize> = (0..groups.len()).collect();
        upload_order.sort_by_key(|&gi| {
            let first = &frame.gp_strokes[groups[gi].range.0];
            if first.onion_fade.is_some() { 0 } else { 1 }
        });
        let mut key_of_group: std::collections::HashMap<(String, String), u64> =
            std::collections::HashMap::new();
        for (slot, &gi) in upload_order.iter().enumerate() {
            let first = &frame.gp_strokes[groups[gi].range.0];
            if first.onion_fade.is_none() {
                key_of_group.insert(
                    (groups[gi].datablock.clone(), groups[gi].layer_name.clone()),
                    GP_LAYER_KEY_BASE + slot as u64 * 4,
                );
            }
        }
        let mut referenced_masks: std::collections::HashSet<(String, String)> =
            std::collections::HashSet::new();
        for group in &groups {
            let first = &frame.gp_strokes[group.range.0];
            if let (Some(mdb), Some(mlayer)) = (&first.mask_datablock, &first.mask_layer) {
                referenced_masks.insert((mdb.clone(), mlayer.clone()));
            }
        }
        for (slot, &gi) in upload_order.iter().enumerate() {
            let group = &groups[gi];
            let key = GP_LAYER_KEY_BASE + slot as u64 * 4;
            let strokes = &frame.gp_strokes[group.range.0..group.range.1];
            let segs =
                crate::grease_pencil::evaluated_gp_segments(strokes, &gp_styles, &gp_onion);
            let fills = crate::grease_pencil::evaluated_gp_fill_vertices(
                strokes,
                &gp_styles,
                &gp_onion,
            );
            if !strokes[0].layer_visible {
                renderer.remove_gp_layer(key);
                renderer.upload_gp_mask_source(key, &segs, &fills)?;
                continue;
            }
            if strokes[0].onion_fade.is_none()
                && referenced_masks.contains(&(group.datablock.clone(), group.layer_name.clone()))
            {
                renderer.upload_gp_mask_source(key, &segs, &fills)?;
            }
            let mask = match (&strokes[0].mask_datablock, &strokes[0].mask_layer) {
                (Some(mdb), Some(mlayer)) => key_of_group
                    .get(&(mdb.clone(), mlayer.clone()))
                    .map(|&mk| (mk, strokes[0].mask_invert)),
                _ => None,
            };
            let blend = if strokes[0].onion_fade.is_some() {
                render_gpu::gp_strokes::GpBlendMode::Normal
            } else {
                strokes[0].blend_mode.to_render()
            };
            renderer.upload_gp_layer_masked(key, &segs, &fills, blend, mask)?;
        }
        for stale in groups.len()..64 {
            renderer.remove_gp_layer(GP_LAYER_KEY_BASE + stale as u64 * 4);
            renderer.remove_gp_mask_source(GP_LAYER_KEY_BASE + stale as u64 * 4);
        }
        // K-GP3 bridge: GP light pool from sun + lookdev settings.
        let gp_lights = render_gpu::gp_strokes::gp_lights_from_settings(
            light_dir,
            self.npr_v3_settings.as_ref(),
        );
        renderer.set_gp_lights(&gp_lights);
        Ok(())
    }

    /// Evaluates at `time_s`, uploads deformed `MeshData` + baked Material Core textures to `RigRenderer`,
    /// and renders an RGBA8 frame (`width * height * 4`).
    pub fn render_frame_rgba(
        &self,
        renderer: &mut RigRenderer,
        width: u32,
        height: u32,
        camera: &Camera3D,
        time_s: f32,
        clear_color: [f32; 4],
        light_dir: Vec3,
    ) -> Result<(EvaluatedSceneFrame, Vec<u8>), String> {
        let frame = self.evaluate_at(time_s)?;
        let mut items = Vec::with_capacity(self.build_order.len());

        let head_fwd_yup = frame
            .poses
            .get("head")
            .map(|p| {
                let fz = (p.world_rot * Vec3::NEG_Y).normalize_or_zero();
                let fy = Vec3::new(fz.x, fz.z, -fz.y).normalize_or_zero();
                if fy.length_squared() > 0.5 {
                    [fy.x, fy.y, fy.z, 1.0]
                } else {
                    [0.0, 0.0, 1.0, 1.0]
                }
            })
            .unwrap_or([0.0, 0.0, 1.0, 1.0]);

        for (idx, id) in self.build_order.iter().enumerate() {
            let Some(part) = frame.parts.get(id) else {
                continue;
            };
            let base_key = 900_000u64 + (idx as u64) * 16;
            renderer.upload_mesh(base_key, &part.mesh_data);

            let (
                texture_key,
                normal_texture_key,
                orm_texture_key,
                emissive_texture_key,
                item_color,
                toon_ov_opt,
            ) = if let Some((maps, toon_ov)) = self.baked_materials.get(id) {
                let a_key = base_key + 1;
                let n_key = base_key + 2;
                let o_key = base_key + 3;
                renderer.upload_rgba_texture_with_space(
                    a_key,
                    maps.albedo.width,
                    maps.albedo.height,
                    &maps.albedo.pixels,
                    TextureColorSpace::Srgb,
                );
                renderer.upload_rgba_texture_with_space(
                    n_key,
                    maps.normal.width,
                    maps.normal.height,
                    &maps.normal.pixels,
                    TextureColorSpace::Normal,
                );
                renderer.upload_rgba_texture_with_space(
                    o_key,
                    maps.orm.width,
                    maps.orm.height,
                    &maps.orm.pixels,
                    TextureColorSpace::Linear,
                );
                let e_key = if let Some(ref em) = maps.emissive {
                    let ek = base_key + 4;
                    renderer.upload_rgba_texture_with_space(
                        ek,
                        em.width,
                        em.height,
                        &em.pixels,
                        TextureColorSpace::Srgb,
                    );
                    Some(ek)
                } else {
                    None
                };
                (
                    Some(a_key),
                    Some(n_key),
                    Some(o_key),
                    e_key,
                    [1.0, 1.0, 1.0, 1.0],
                    *toon_ov,
                )
            } else {
                let srgb = [
                    part.base_color[0].clamp(0.0, 1.0),
                    part.base_color[1].clamp(0.0, 1.0),
                    part.base_color[2].clamp(0.0, 1.0),
                    part.base_color[3].clamp(0.0, 1.0),
                ];
                (None, None, None, None, srgb, None)
            };

            let st = &self.visual_style;
            let (surface_mode, mtoon_params, rim_strength, normal_scale, double_sided) =
                if let Some(tov) = toon_ov_opt {
                    let sm = match tov.surface_mode {
                        Some(material::SurfaceShaderMode::FaceSdf) => 1u8,
                        Some(material::SurfaceShaderMode::AnisotropicStrand) => 2u8,
                        _ => 0u8,
                    };
                    let n_sc = if sm == 1 {
                        (st.normal_scale * 0.5).min(0.06)
                    } else {
                        st.normal_scale
                    };
                    (
                        sm,
                        [
                            tov.shade_shift.unwrap_or(st.shade_shift),
                            tov.shade_toony.unwrap_or(st.shade_toony),
                            0.0,
                            1.0,
                        ],
                        tov.rim_strength.unwrap_or(st.rim_strength),
                        n_sc,
                        id == "cloak",
                    )
                } else {
                    (
                        0u8,
                        [st.shade_shift, st.shade_toony, 0.0, 1.0],
                        st.rim_strength,
                        st.normal_scale,
                        id == "cloak",
                    )
                };

            let st_tint = st.shadow_tint;
            items.push(DrawItem {
                mesh_key: base_key,
                model: Mat4::IDENTITY,
                base_color: item_color,
                shadow_color: [
                    item_color[0] * st_tint[0],
                    item_color[1] * st_tint[1],
                    item_color[2] * st_tint[2],
                    1.0,
                ],
                outline_color: st.outline_color,
                outline_width: if surface_mode == 1 {
                    st.outline_width * 0.78
                } else {
                    st.outline_width
                },
                rim_strength,
                texture_key,
                kind: DrawKind::MToon,
                mtoon_params,
                object_id: (idx + 1) as u32,
                normal_texture_key,
                orm_texture_key,
                emissive_texture_key,
                normal_scale,
                ao_strength: 0.85,
                surface_mode,
                double_sided,
                pbr_factors: [part.roughness, part.metallic, 0.0, 1.0],
                emissive_factor: part.emissive,
                head_forward: head_fwd_yup,
                ..DrawItem::default()
            });
        }

        if !self.emitter_specs.is_empty() {
            const PARTICLE_MESH_KEY: u64 = 999_900;
            let sphere_poly = geometry::core::primitives::make_sphere(1.0, 8, 6, 1);
            let p_mesh = poly_mesh_to_mesh_data(&sphere_poly);
            renderer.upload_mesh(PARTICLE_MESH_KEY, &p_mesh);
            let dur = self.motion_duration_s.max(2.0);
            for (_, origin, spec, intensity) in &self.emitter_specs {
                if let Ok(instances) = motion::extract_particle_render_instances(
                    spec,
                    Vec3::from_array(*origin),
                    time_s.max(0.0),
                    dur,
                    *intensity,
                    None,
                ) {
                    for inst in instances {
                        let c = inst.color;
                        items.push(DrawItem {
                            mesh_key: PARTICLE_MESH_KEY,
                            model: Mat4::from_cols_array_2d(&inst.transform),
                            base_color: c,
                            shadow_color: c,
                            outline_width: 0.0,
                            rim_strength: 0.0,
                            kind: DrawKind::ToonNoOutline,
                            emissive_factor: [c[0] * 0.35, c[1] * 0.35, c[2] * 0.35],
                            ..DrawItem::default()
                        });
                    }
                }
            }
        }

        if let Some(rp) = self.render_profile {
            renderer.set_render_profile(rp);
        }
        if self.npr_v3_settings.is_some() {
            renderer.set_npr_v3_settings(self.npr_v3_settings.clone());
        }
        self.upload_evaluated_gp(renderer, &frame, light_dir)?;
        // B4 bridge: Rig2D placements deform + upload as mesh items.
        for (pi, placement) in self.rig2d_placements.iter().enumerate() {
            let meshes = crate::bridges::rig2d_bridge::rig2d_placement_meshes(placement);
            for (mi, (_mesh_name, mesh, model, color)) in meshes.into_iter().enumerate() {
                let mesh_key = 999_980u64 + (pi as u64) * 16 + mi as u64;
                renderer.upload_mesh(mesh_key, &mesh);
                let model = if placement.transform.billboard {
                    crate::bridges::rig2d_bridge::rig2d_billboard_model(
                        camera.eye,
                        glam::Vec3::from_array(placement.transform.translation),
                        glam::Vec3::from_array(placement.transform.scale),
                    )
                } else {
                    model
                };
                let st_tint = self.visual_style.shadow_tint;
                items.push(DrawItem {
                    mesh_key,
                    model,
                    base_color: color,
                    shadow_color: [
                        color[0] * st_tint[0],
                        color[1] * st_tint[1],
                        color[2] * st_tint[2],
                        1.0,
                    ],
                    outline_color: self.visual_style.outline_color,
                    kind: DrawKind::ToonNoOutline,
                    ..DrawItem::default()
                });
            }
        }
        let rgba =
            renderer.render_frame_rgba(width, height, clear_color, light_dir, camera, &items)?;
        Ok((frame, rgba))
    }

    /// K-GP25 render (D8): renders only the Grease Pencil accumulation
    /// pass (`AovChannel::GreasePencil`) over transparent black —
    /// premultiplied GP color/alpha with no scene meshes.
    pub fn render_gp_aov_rgba(
        &self,
        renderer: &mut RigRenderer,
        width: u32,
        height: u32,
        camera: &Camera3D,
        time_s: f32,
        light_dir: Vec3,
    ) -> Result<(EvaluatedSceneFrame, Vec<u8>), String> {
        let frame = self.evaluate_at(time_s)?;
        self.upload_evaluated_gp(renderer, &frame, light_dir)?;
        if let Some(rp) = self.render_profile {
            renderer.set_render_profile(rp);
        }
        if self.npr_v3_settings.is_some() {
            renderer.set_npr_v3_settings(self.npr_v3_settings.clone());
        }
        let rgba = renderer.render_frame_rgba(
            width,
            height,
            [0.0, 0.0, 0.0, 0.0],
            light_dir,
            camera,
            &[],
        )?;
        Ok((frame, rgba))
    }

    /// Renders this animated 3D `UnifiedScene` across `0..duration_s` at `fps` directly into an
    /// H.264 MP4 file via `aetheria-render` (`wgpu`) or `jolteon-cpu`, muxing optional generic
    /// audio/SFX tracks natively through FFmpeg (zero HTML/JS or browser CDP).
    pub fn render_video_mp4(
        &mut self,
        renderer: Option<&mut RigRenderer>,
        req: &crate::video_export::UnifiedVideoRenderRequest,
    ) -> Result<crate::video_export::UnifiedVideoRenderResult, String> {
        crate::video_export::render_unified_scene_to_mp4(self, renderer, req)
    }
}
