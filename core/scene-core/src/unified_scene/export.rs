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
        mut renderer: Option<&mut RigRenderer>,
        width: u32,
        height: u32,
        camera: &Camera3D,
        time_s: f32,
        clear_color: [f32; 4],
        light_dir: Vec3,
        offline_options: &OfflineRenderOptions,
    ) -> Result<(EvaluatedSceneFrame, Vec<u8>, Option<String>), String> {
        let want_passes = self.compositor_viewport_mode != crate::compositor::ViewportCompositorMode::Disabled
            && self.compositor_dag.is_some();
        let needs_gp = want_passes
            && self
                .compositor_dag
                .as_ref()
                .map(|d| d.needs_grease_pencil_pass())
                .unwrap_or(false);
        let (frame, mut rgba, summary, extra_passes) = self.render_frame_with_backend_raw_and_passes_ex(
            backend,
            renderer.as_deref_mut(),
            width,
            height,
            camera,
            time_s,
            clear_color,
            light_dir,
            offline_options,
            want_passes,
            needs_gp,
        )?;
        if let Some(ref comp) = self.compositor {
            comp.apply_rgba8(width, height, &mut rgba)?;
        }
        // K-CMP1.4: branching DAG after the legacy pass chain, gated by the
        // viewport mode (Disabled skips previews; final video export uses
        // the raw path and always composites).
        if want_passes {
            if let Some(ref dag) = self.compositor_dag {
                dag.apply_to_rgba8_with_passes(
                    width,
                    height,
                    &mut rgba,
                    extra_passes,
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
        let (frame, rgba, summary, _) = self.render_frame_with_backend_raw_and_passes_ex(
            backend,
            renderer,
            width,
            height,
            camera,
            time_s,
            clear_color,
            light_dir,
            offline_options,
            false,
            false,
        )?;
        Ok((frame, rgba, summary))
    }

    /// Internal unified raw render + named AOV pass extraction (`REN-07`: Depth, Normal, ObjectMask, Specular, GreasePencil).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_frame_with_backend_raw_and_passes_ex(
        &self,
        backend: RenderBackend,
        mut renderer: Option<&mut RigRenderer>,
        width: u32,
        height: u32,
        camera: &Camera3D,
        time_s: f32,
        clear_color: [f32; 4],
        light_dir: Vec3,
        offline_options: &OfflineRenderOptions,
        collect_passes: bool,
        needs_gp_aov: bool,
    ) -> Result<
        (
            EvaluatedSceneFrame,
            Vec<u8>,
            Option<String>,
            BTreeMap<String, crate::compositor::FloatImage>,
        ),
        String,
    > {
        match backend {
            RenderBackend::AetheriaWgpu => {
                let r = renderer.as_deref_mut().ok_or_else(|| {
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
                let mut extra_passes = if collect_passes {
                    if let Ok(gbuf) = r.readback_gbuffer_passes() {
                        build_dag_aov_passes_from_gpu(&gbuf)
                    } else {
                        BTreeMap::new()
                    }
                } else {
                    BTreeMap::new()
                };
                if collect_passes && needs_gp_aov {
                    let (_, gp_aov) =
                        self.render_gp_aov_rgba(r, width, height, camera, time_s, light_dir)?;
                    extra_passes.insert(
                        "GreasePencil".to_string(),
                        crate::compositor::FloatImage::from_rgba8(width, height, &gp_aov)?,
                    );
                }
                Ok((frame, rgba, None, extra_passes))
            }
            RenderBackend::JolteonCpu { path_traced, spp } => {
                let has_lineart = self.grease_pencil_datablocks.values().any(|db| {
                    db.modifier_stack.modifiers.iter().any(|e| {
                        matches!(e.modifier, crate::grease_pencil::GpModifier::LineArt { .. })
                    })
                });
                let frame = if has_lineart {
                    self.evaluate_at_uncached_ex_cam(time_s, true, Some(camera.eye))?
                } else {
                    self.evaluate_at(time_s)?
                };
                let layer_ov = self
                    .active_view_layer_spec()
                    .and_then(|l| l.material_override.as_deref())
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false);
                let direct_parts: Vec<DirectJolteonPart<'_>> = self
                    .build_order
                    .iter()
                    .filter_map(|id| {
                        let part = frame.parts.get(id)?;
                        let baked_maps = if layer_ov {
                            None
                        } else {
                            self.baked_materials.get(id).map(|(maps, _)| maps)
                        };
                        let lobes = baked_maps
                            .and_then(|maps| maps.surface_lobes)
                            .filter(|l| l.is_non_default())
                            .map(|l| render_cpu::ir::OpenPbrParams {
                                specular_ior: l.ior,
                                sss_weight: l.subsurface_weight,
                                transmission_weight: l.transmission_weight,
                                coat_weight: l.coat_weight,
                                coat_roughness: l.coat_roughness,
                                fuzz_weight: l.sheen_weight,
                                ..render_cpu::ir::OpenPbrParams::default()
                            });
                        Some(DirectJolteonPart {
                            name: id.as_str(),
                            mesh: &part.mesh_data,
                            base_color: part.base_color,
                            metallic: part.metallic,
                            roughness: part.roughness,
                            emissive: part.emissive,
                            baked_maps,
                            lobes,
                        })
                    })
                    .collect();
                let transparent_bg = clear_color[3] < 0.5;
                // K-REN1: forward the key light direction as a physical Sun and
                // any camera DoF params evaluated into the frame (K-MOT10),
                // plus K-SIM21 volumetric grids (`frame.volume_grids`).
                let mut offline_opts = offline_options.clone();
                offline_opts
                    .volume_grids
                    .extend(frame.volume_grids.values().cloned());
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
                let mut extra_passes = if collect_passes {
                    build_dag_aov_passes_from_jolteon(&out.buffers)
                } else {
                    BTreeMap::new()
                };
                if !frame.gp_strokes.is_empty() {
                    let ndc_depth = build_cpu_gp_ndc_depth(
                        &out,
                        camera,
                        camera.view_proj((width as f32 / height.max(1) as f32).max(0.1)),
                        width,
                        height,
                        path_traced,
                    );
                    self.render_cpu_gp_overlay(
                        &frame,
                        &mut out.rgba8,
                        width,
                        height,
                        camera,
                        ndc_depth.as_deref(),
                        light_dir,
                        &offline_opts,
                    );
                    if collect_passes && needs_gp_aov {
                        let mut gp_aov = vec![0u8; (width as usize) * (height as usize) * 4];
                        self.render_cpu_gp_overlay(
                            &frame,
                            &mut gp_aov,
                            width,
                            height,
                            camera,
                            ndc_depth.as_deref(),
                            light_dir,
                            &offline_opts,
                        );
                        extra_passes.insert(
                            "GreasePencil".to_string(),
                            crate::compositor::FloatImage::from_rgba8(width, height, &gp_aov)?,
                        );
                    }
                } else if collect_passes && needs_gp_aov {
                    let gp_aov = vec![0u8; (width as usize) * (height as usize) * 4];
                    extra_passes.insert(
                        "GreasePencil".to_string(),
                        crate::compositor::FloatImage::from_rgba8(width, height, &gp_aov)?,
                    );
                }
                if transparent_bg {
                    for px in out.rgba8.chunks_exact_mut(4) {
                        if px[3] == 0 {
                            px[0] = 0;
                            px[1] = 0;
                            px[2] = 0;
                        }
                    }
                }
                if out.audit.nan_count > 0 {
                    return Err(format!(
                        "[CHECK] JolteonCpu render produced {} NaN pixels",
                        out.audit.nan_count
                    ));
                }
                Ok((frame, out.rgba8, Some(out.summary), extra_passes))
            }
        }
    }

    fn render_cpu_gp_overlay(
        &self,
        frame: &EvaluatedSceneFrame,
        rgba8: &mut [u8],
        width: u32,
        height: u32,
        camera: &Camera3D,
        ndc_depth: Option<&[f32]>,
        light_dir: Vec3,
        offline_opts: &OfflineRenderOptions,
    ) {
        let mut gp_onion: std::collections::BTreeMap<
            String,
            crate::grease_pencil::GpOnionSettings,
        > = std::collections::BTreeMap::new();
        let mut referenced_masks: std::collections::HashSet<(String, String)> =
            std::collections::HashSet::new();
        for datablock in self.grease_pencil_datablocks.values() {
            gp_onion.insert(datablock.name.clone(), datablock.onion.clone());
            for layer in &datablock.layers {
                for mask in &layer.masks {
                    referenced_masks.insert((datablock.name.clone(), mask.layer_name.clone()));
                }
            }
        }

        // Group consecutive evaluated strokes per (datablock, layer, onion).
        struct CpuGpGroup<'a> {
            db: &'a str,
            li: usize,
            layer_name: String,
            is_onion: bool,
            slice: &'a [EvaluatedGpStroke],
        }
        let mut groups: Vec<CpuGpGroup<'_>> = Vec::new();
        let mut start = 0usize;
        while start < frame.gp_strokes.len() {
            let db = frame.gp_strokes[start].datablock.as_str();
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
                .get(db)
                .and_then(|d| d.layers.get(li))
                .map(|l| l.name.clone())
                .unwrap_or_default();
            let slice = &frame.gp_strokes[start..end];
            let is_onion = slice[0].onion_fade.is_some();
            if !is_onion {
                if let Some(m) = slice[0]
                    .mask_datablock
                    .as_ref()
                    .zip(slice[0].mask_layer.as_ref())
                {
                    referenced_masks.insert((m.0.clone(), m.1.clone()));
                }
            }
            groups.push(CpuGpGroup {
                db,
                li,
                layer_name,
                is_onion,
                slice,
            });
            start = end;
        }

        let mut styles_cache: std::collections::HashMap<
            String,
            BTreeMap<String, crate::grease_pencil::GpMaterialStyle>,
        > = std::collections::HashMap::new();
        let mut mask_sources: std::collections::HashMap<
            (String, String),
            (
                Vec<render_cpu::cpu::gp::CpuGpFillTriangle>,
                Vec<render_cpu::cpu::gp::CpuGpSegmentEx>,
            ),
        > = std::collections::HashMap::new();
        for g in &groups {
            if g.is_onion
                || !referenced_masks.contains(&(g.db.to_string(), g.layer_name.clone()))
            {
                continue;
            }
            let styles = styles_cache
                .entry(g.db.to_string())
                .or_insert_with(|| self.gp_styles_for_datablock(g.db, &frame.gp_parameters));
            let (fills_ex, segs_ex) = build_cpu_gp_segments_and_fills(g.slice, styles, &gp_onion);
            let mask_tris = fills_ex.into_iter().map(|f| f.tri).collect();
            mask_sources.insert(
                (g.db.to_string(), g.layer_name.clone()),
                (mask_tris, segs_ex),
            );
        }

        let mut raw_cpu_layers: Vec<(bool, render_cpu::cpu::gp::CpuGpLayerEx)> = Vec::new();
        for g in &groups {
            if !g.slice[0].layer_visible {
                continue;
            }
            let styles = styles_cache
                .entry(g.db.to_string())
                .or_insert_with(|| self.gp_styles_for_datablock(g.db, &frame.gp_parameters));
            let (fills_ex, segs_ex) = build_cpu_gp_segments_and_fills(g.slice, styles, &gp_onion);
            let blend_mode = gp_blend_to_cpu(g.slice[0].blend_mode, g.is_onion);
            let mut masks = Vec::new();
            if !g.is_onion {
                let layer_masks = self
                    .grease_pencil_datablocks
                    .get(g.db)
                    .and_then(|d| d.layers.get(g.li))
                    .map(|l| l.masks.as_slice())
                    .unwrap_or(&[]);
                if !layer_masks.is_empty() {
                    for m in layer_masks {
                        if let Some((mf, ms)) =
                            mask_sources.get(&(g.db.to_string(), m.layer_name.clone()))
                        {
                            masks.push((mf.clone(), ms.clone(), m.invert));
                        }
                    }
                } else if let (Some(mdb), Some(mlayer)) =
                    (&g.slice[0].mask_datablock, &g.slice[0].mask_layer)
                {
                    if let Some((mf, ms)) = mask_sources.get(&(mdb.clone(), mlayer.clone())) {
                        masks.push((mf.clone(), ms.clone(), g.slice[0].mask_invert));
                    }
                }
            }
            let any_depth_3d =
                segs_ex.iter().any(|s| s.depth_order_3d) || fills_ex.iter().any(|f| f.depth_order_3d);
            let any_lights =
                segs_ex.iter().any(|s| s.use_lights) || fills_ex.iter().any(|f| f.use_lights);
            let layer_fill_tex = g.slice.iter().find_map(|ev| {
                ev.material
                    .as_ref()
                    .and_then(|m| styles.get(m))
                    .and_then(|s| s.fill_texture.as_ref())
                    .map(|t| render_cpu::cpu::gp::CpuGpTexture {
                        width: t.width,
                        height: t.height,
                        rgba: t.rgba.clone(),
                    })
            });
            let layer_stroke_tex = g.slice.iter().find_map(|ev| {
                ev.material
                    .as_ref()
                    .and_then(|m| styles.get(m))
                    .and_then(|s| s.stroke_texture.as_ref())
                    .map(|t| render_cpu::cpu::gp::CpuGpTexture {
                        width: t.width,
                        height: t.height,
                        rgba: t.rgba.clone(),
                    })
            });
            raw_cpu_layers.push((
                g.is_onion,
                render_cpu::cpu::gp::CpuGpLayerEx {
                    layer: render_cpu::cpu::gp::CpuGpLayer {
                        opacity: 1.0,
                        blend_mode,
                        fills: Vec::new(),
                        segments: Vec::new(),
                    },
                    fills_ex,
                    segments_ex: segs_ex,
                    depth_order_3d: any_depth_3d,
                    use_lights: any_lights,
                    masks,
                    fill_texture: layer_fill_tex,
                    stroke_texture: layer_stroke_tex,
                    ..Default::default()
                },
            ));
        }
        raw_cpu_layers.sort_by_key(|(is_onion, _)| if *is_onion { 0 } else { 1 });
        let cpu_layers: Vec<_> = raw_cpu_layers.into_iter().map(|(_, l)| l).collect();
        let aspect = (width as f32 / height.max(1) as f32).max(0.1);
        let vp = camera.view_proj(aspect);
        let cpu_lights = self.build_cpu_gp_lights(light_dir, offline_opts);
        render_cpu::cpu::gp::rasterize_gp_layers_rgba_srgb_ex(
            rgba8,
            width,
            height,
            vp.to_cols_array_2d(),
            camera.proj_11(aspect),
            ndc_depth,
            &cpu_layers,
            &cpu_lights,
        );
    }

    fn gp_shader_fx_to_gpu(
        stack: &crate::grease_pencil::GpShaderFxStack,
        dist_fac: f32,
    ) -> Vec<render_gpu::pipeline::gp_fx::GpuGpShaderFx> {
        use crate::grease_pencil::{fx::GpFlipAxis, GpShaderFx};
        use render_gpu::pipeline::gp_fx::GpuGpShaderFx;
        let df = dist_fac.max(1e-4);
        stack
            .effects
            .iter()
            .filter(|e| e.enabled)
            .map(|e| match &e.effect {
                GpShaderFx::Blur { radius } => GpuGpShaderFx::Blur {
                    radius_px: (radius * df).max(0.0),
                    samples: 8,
                    rotation_deg: 0.0,
                },
                GpShaderFx::Colorize {
                    hue_shift_deg,
                    saturation,
                } => {
                    if hue_shift_deg.abs() < 1e-3 && *saturation < 1.0 {
                        GpuGpShaderFx::Colorize {
                            mode: 0,
                            tint: [1.0; 4],
                            factor: (1.0 - saturation.clamp(0.0, 1.0)),
                        }
                    } else {
                        let a = (*hue_shift_deg as f64).to_radians();
                        let (sa, ca) = a.sin_cos();
                        let sat = (*saturation as f64).max(0.0);
                        let i2 = 0.6 * ca * sat;
                        let q2 = 0.6 * sa * sat;
                        let y = 0.5f64;
                        let tint = [
                            (y + 0.956 * i2 + 0.619 * q2).clamp(0.0, 1.0) as f32,
                            (y - 0.272 * i2 - 0.647 * q2).clamp(0.0, 1.0) as f32,
                            (y - 1.106 * i2 + 1.703 * q2).clamp(0.0, 1.0) as f32,
                            1.0,
                        ];
                        GpuGpShaderFx::Colorize {
                            mode: 4,
                            tint,
                            factor: (hue_shift_deg.abs() / 180.0)
                                .max(1.0 - saturation.clamp(0.0, 1.0))
                                .clamp(0.25, 1.0),
                        }
                    }
                }
                GpShaderFx::Flip { axis } => GpuGpShaderFx::Flip {
                    horizontal: matches!(axis, GpFlipAxis::X),
                    vertical: matches!(axis, GpFlipAxis::Y),
                },
                GpShaderFx::Glow {
                    radius,
                    strength,
                    color,
                } => GpuGpShaderFx::Glow {
                    color: *color,
                    threshold: 0.05,
                    radius_px: radius.max(0.0),
                    blend_alpha: strength.clamp(0.0, 1.0),
                },
                GpShaderFx::Pixelize { cell_size } => {
                    let px = (cell_size * df).max(1.0);
                    GpuGpShaderFx::Pixelize { size_px: [px, px] }
                }
                GpShaderFx::Rim {
                    strength,
                    color,
                    offset,
                    blur,
                    mask_color,
                } => {
                    let off = offset.unwrap_or([50.0, 50.0]);
                    let b = blur.unwrap_or(10.0).max(0.0);
                    GpuGpShaderFx::Rim {
                        rim_color: [
                            color[0],
                            color[1],
                            color[2],
                            color[3] * strength.clamp(0.0, 1.0),
                        ],
                        mask_color: mask_color.unwrap_or([0.0; 4]),
                        offset_px: [off[0] * df, -off[1] * df],
                        blur_px: b * df,
                    }
                }
                GpShaderFx::Shadow {
                    offset,
                    strength,
                    blur_radius,
                } => GpuGpShaderFx::Shadow {
                    color: [0.0, 0.0, 0.0, strength.clamp(0.0, 1.0)],
                    offset_px: [offset[0] * df, -offset[1] * df],
                    blur_px: (blur_radius * df).max(0.0),
                    scale: [1.0, 1.0],
                    rotation_deg: 0.0,
                },
                GpShaderFx::Swirl { angle_deg, radius } => GpuGpShaderFx::Swirl {
                    angle_deg: *angle_deg,
                    radius_px: (radius * df).max(0.0),
                    center_uv: [0.5, 0.5],
                },
                GpShaderFx::Wave {
                    amplitude,
                    frequency,
                    phase,
                } => {
                    let period = if *frequency > 1e-4 {
                        ((std::f32::consts::TAU / *frequency) * df).max(4.0)
                    } else {
                        64.0 * df
                    };
                    GpuGpShaderFx::Wave {
                        amplitude_px: amplitude * df,
                        period_px: period,
                        phase: *phase,
                        orientation: 1,
                    }
                }
            })
            .collect()
    }

    fn evaluate_at_for_gpu(
        &self,
        time_s: f32,
        camera_eye: Option<Vec3>,
    ) -> Result<EvaluatedSceneFrame, String> {
        let has_gpu_fx = self
            .grease_pencil_datablocks
            .values()
            .any(|db| db.shader_fx.effects.iter().any(|e| e.enabled));
        let has_lineart = self.grease_pencil_datablocks.values().any(|db| {
            db.modifier_stack.modifiers.iter().any(|e| {
                matches!(e.modifier, crate::grease_pencil::GpModifier::LineArt { .. })
            })
        });
        if has_gpu_fx || has_lineart {
            self.evaluate_at_uncached_ex_cam(time_s, !has_gpu_fx, camera_eye)
        } else {
            self.evaluate_at(time_s)
        }
    }

    /// Uploads evaluated GP strokes/fills/lights to the renderer
    /// (shared by full-frame and GP-AOV renders, kernel D8).
    fn upload_evaluated_gp(
        &self,
        renderer: &mut RigRenderer,
        frame: &EvaluatedSceneFrame,
        width: u32,
        height: u32,
        camera: &Camera3D,
        light_dir: Vec3,
    ) -> Result<(), String> {
        // K-GP1/K-GP6 bridge: upload evaluated GP grouped per
        // (datablock, layer) with the layer blend and full multi-mask stack;
        // stale slots cleared.
        const GP_LAYER_KEY_BASE: u64 = 999_920;
        // Group consecutive evaluated strokes per (datablock, layer).
        struct GpGroup {
            datablock: String,
            layer_index: usize,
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
                    layer_index: li,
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
            let layer_masks = self
                .grease_pencil_datablocks
                .get(&group.datablock)
                .and_then(|d| d.layers.get(group.layer_index))
                .map(|l| l.masks.as_slice())
                .unwrap_or(&[]);
            if !layer_masks.is_empty() {
                for m in layer_masks {
                    referenced_masks.insert((group.datablock.clone(), m.layer_name.clone()));
                }
            } else {
                let first = &frame.gp_strokes[group.range.0];
                if let (Some(mdb), Some(mlayer)) = (&first.mask_datablock, &first.mask_layer) {
                    referenced_masks.insert((mdb.clone(), mlayer.clone()));
                }
            }
        }
        let mut styles_cache: std::collections::HashMap<
            String,
            BTreeMap<String, crate::grease_pencil::GpMaterialStyle>,
        > = std::collections::HashMap::new();
        for (slot, &gi) in upload_order.iter().enumerate() {
            let group = &groups[gi];
            let key = GP_LAYER_KEY_BASE + slot as u64 * 4;
            let strokes = &frame.gp_strokes[group.range.0..group.range.1];
            let gp_styles = styles_cache
                .entry(group.datablock.clone())
                .or_insert_with(|| {
                    self.gp_styles_for_datablock(&group.datablock, &frame.gp_parameters)
                });
            let segs =
                crate::grease_pencil::evaluated_gp_segments(strokes, gp_styles, &gp_onion);
            let fills = crate::grease_pencil::evaluated_gp_fill_vertices(
                strokes,
                gp_styles,
                &gp_onion,
            );
            if !strokes[0].layer_visible {
                renderer.remove_gp_layer(key);
                renderer.remove_gp_layer_shader_fx(key);
                renderer.upload_gp_mask_source(key, &segs, &fills)?;
                continue;
            }
            if strokes[0].onion_fade.is_none()
                && referenced_masks.contains(&(group.datablock.clone(), group.layer_name.clone()))
            {
                renderer.upload_gp_mask_source(key, &segs, &fills)?;
            }
            let masks: Vec<(u64, bool)> = if strokes[0].onion_fade.is_some() {
                Vec::new()
            } else {
                let layer_masks = self
                    .grease_pencil_datablocks
                    .get(&group.datablock)
                    .and_then(|d| d.layers.get(group.layer_index))
                    .map(|l| l.masks.as_slice())
                    .unwrap_or(&[]);
                if !layer_masks.is_empty() {
                    layer_masks
                        .iter()
                        .filter_map(|m| {
                            key_of_group
                                .get(&(group.datablock.clone(), m.layer_name.clone()))
                                .map(|&mk| (mk, m.invert))
                        })
                        .collect()
                } else if let (Some(mdb), Some(mlayer)) =
                    (&strokes[0].mask_datablock, &strokes[0].mask_layer)
                {
                    key_of_group
                        .get(&(mdb.clone(), mlayer.clone()))
                        .map(|&mk| vec![(mk, strokes[0].mask_invert)])
                        .unwrap_or_default()
                } else {
                    Vec::new()
                }
            };
            let blend = if strokes[0].onion_fade.is_some() {
                render_gpu::gp_strokes::GpBlendMode::Normal
            } else {
                strokes[0].blend_mode.to_render()
            };
            renderer.upload_gp_layer_multi_masked(key, &segs, &fills, blend, &masks)?;
            let stroke_tex = strokes.iter().find_map(|ev| {
                ev.material
                    .as_ref()
                    .and_then(|m| gp_styles.get(m))
                    .and_then(|s| s.stroke_texture.as_ref())
            });
            let fill_tex = strokes.iter().find_map(|ev| {
                ev.material
                    .as_ref()
                    .and_then(|m| gp_styles.get(m))
                    .and_then(|s| s.fill_texture.as_ref())
            });
            renderer.upload_gp_layer_textures(
                key,
                stroke_tex.map(|t| (t.rgba.as_slice(), t.width, t.height)),
                fill_tex.map(|t| (t.rgba.as_slice(), t.width, t.height)),
            );
            if strokes[0].onion_fade.is_some() {
                renderer.remove_gp_layer_shader_fx(key);
            } else if let Some(db) = self.grease_pencil_datablocks.get(&group.datablock) {
                let fx_override = super::evaluation::apply_gp_shader_fx_param_overrides(
                    &group.datablock,
                    &db.shader_fx,
                    &frame.gp_parameters,
                );
                let aspect = (width as f32 / height.max(1) as f32).max(0.1);
                let clip_w = (camera.view_proj(aspect) * glam::Vec4::new(0.0, 0.0, 0.0, 1.0))
                    .w
                    .abs()
                    .max(0.1);
                let dist_fac =
                    ((camera.proj_11(aspect) * height as f32) / (2000.0 * clip_w)).max(1e-4);
                let gpu_fx = Self::gp_shader_fx_to_gpu(
                    fx_override.as_ref().unwrap_or(&db.shader_fx),
                    dist_fac,
                );
                renderer.set_gp_layer_shader_fx(key, &gpu_fx);
            } else {
                renderer.remove_gp_layer_shader_fx(key);
            }
        }
        for stale in groups.len()..64 {
            let skey = GP_LAYER_KEY_BASE + stale as u64 * 4;
            renderer.remove_gp_layer(skey);
            renderer.remove_gp_layer_shader_fx(skey);
            renderer.remove_gp_mask_source(skey);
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
        let frame = self.evaluate_at_for_gpu(time_s, Some(camera.eye))?;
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

            let layer_override_active = self
                .active_view_layer_spec()
                .and_then(|l| l.material_override.as_deref())
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
            let (
                texture_key,
                normal_texture_key,
                orm_texture_key,
                emissive_texture_key,
                item_color,
                toon_ov_opt,
            ) = if let Some((maps, toon_ov)) = if layer_override_active { None } else { self.baked_materials.get(id) } {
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
        for (entity_id, wgsl_src) in &self.compiled_wgsl_materials {
            if !renderer.has_compiled_material_wgsl(entity_id) {
                let _ = renderer.register_material_wgsl(entity_id, wgsl_src);
            }
        }
        renderer.clear_sim_volumes();
        for (vi, vol) in frame.volume_grids.values().enumerate() {
            let gpu_grid = render_gpu::SimVolumeGrid {
                dims: vol.dims,
                bounds_min: glam::Vec3::new(vol.bounds_min.x, vol.bounds_min.y, vol.bounds_min.z),
                bounds_max: glam::Vec3::new(vol.bounds_max.x, vol.bounds_max.y, vol.bounds_max.z),
                density: vol.density.clone(),
                temperature: vol.temperature.clone(),
                color: vol
                    .color
                    .iter()
                    .map(|c| [c.x, c.y, c.z])
                    .collect(),
                albedo: [vol.albedo.x, vol.albedo.y, vol.albedo.z],
                sigma_scale: vol.sigma_scale,
                emission_scale: vol.emission_scale,
                anisotropy: vol.anisotropy,
            };
            renderer.upload_sim_volume(vi as u64 + 1, &gpu_grid)?;
        }
        self.upload_evaluated_gp(renderer, &frame, width, height, camera, light_dir)?;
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
        let frame = self.evaluate_at_for_gpu(time_s, Some(camera.eye))?;
        self.upload_evaluated_gp(renderer, &frame, width, height, camera, light_dir)?;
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

    /// Renders only Grease Pencil strokes/fills on the CPU rasterizer over transparent black.
    pub fn render_gp_aov_cpu_rgba(
        &self,
        width: u32,
        height: u32,
        camera: &Camera3D,
        time_s: f32,
        light_dir: Vec3,
    ) -> Result<(EvaluatedSceneFrame, Vec<u8>), String> {
        let frame = self.evaluate_at_uncached_ex_cam(time_s, true, Some(camera.eye))?;
        let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];
        if !frame.gp_strokes.is_empty() {
            let offline_opts = OfflineRenderOptions::default();
            self.render_cpu_gp_overlay(
                &frame,
                &mut rgba,
                width,
                height,
                camera,
                None,
                light_dir,
                &offline_opts,
            );
            for px in rgba.chunks_exact_mut(4) {
                if px[3] == 0 {
                    px[0] = 0;
                    px[1] = 0;
                    px[2] = 0;
                }
            }
        }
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

    fn gp_styles_for_datablock(
        &self,
        db_name: &str,
        gp_parameters: &BTreeMap<String, f64>,
    ) -> BTreeMap<String, crate::grease_pencil::GpMaterialStyle> {
        let mut gp_styles = BTreeMap::new();
        if let Some(db) = self.grease_pencil_datablocks.get(db_name) {
            for (name, style) in &db.material_styles {
                gp_styles.insert(name.clone(), style.clone());
            }
        }
        for datablock in self.grease_pencil_datablocks.values() {
            for (name, style) in &datablock.material_styles {
                gp_styles.entry(name.clone()).or_insert_with(|| style.clone());
            }
        }
        if !gp_parameters.is_empty() && !gp_styles.is_empty() {
            let mat_prefix = format!("gp:{db_name}/material/");
            for (path, val) in gp_parameters {
                let Some(rest) = path.strip_prefix(&mat_prefix) else {
                    continue;
                };
                let Some((mat_name, field)) = rest.split_once('/') else {
                    continue;
                };
                let Some(style) = gp_styles.get_mut(mat_name) else {
                    continue;
                };
                let c = (*val as f32).clamp(0.0, 1.0);
                match field {
                    "color_r" => style.stroke_color[0] = c,
                    "color_g" => style.stroke_color[1] = c,
                    "color_b" => style.stroke_color[2] = c,
                    // `p.color[3]` already carries the overridden alpha.
                    "color_a" => style.stroke_color[3] = 1.0,
                    "fill_color_r" => style.fill_color[0] = c,
                    "fill_color_g" => style.fill_color[1] = c,
                    "fill_color_b" => style.fill_color[2] = c,
                    "fill_color_a" => style.fill_color[3] = c,
                    // `stroke.fill_opacity` already carries the overridden opacity.
                    "fill_opacity" => style.fill_opacity = 1.0,
                    _ => {}
                }
            }
        }
        gp_styles
    }

    fn build_cpu_gp_lights(
        &self,
        light_dir: Vec3,
        offline_options: &OfflineRenderOptions,
    ) -> Vec<render_cpu::cpu::gp::CpuGpLight> {
        use render_cpu::cpu::gp::CpuGpLight;
        let mut out = Vec::new();
        if let Some(s) = self.npr_v3_settings.as_ref() {
            let ambient = [
                s.ibl_sky_tint[0] * s.ibl_intensity,
                s.ibl_sky_tint[1] * s.ibl_intensity,
                s.ibl_sky_tint[2] * s.ibl_intensity,
            ];
            if ambient.iter().any(|v| *v > 0.0) {
                out.push(CpuGpLight::ambient(ambient, 1.0));
            }
            for l in &s.extra_lights {
                match l.kind {
                    render_gpu::schema::GpuLightKind::Point => {
                        out.push(CpuGpLight::point(l.position, l.color, l.intensity));
                    }
                    render_gpu::schema::GpuLightKind::Spot => {
                        out.push(CpuGpLight::spot(
                            l.position,
                            l.direction,
                            l.color,
                            l.intensity,
                            l.spot_outer_cos,
                        ));
                    }
                    render_gpu::schema::GpuLightKind::AreaRect
                    | render_gpu::schema::GpuLightKind::AreaDisk => {
                        out.push(CpuGpLight::spot(
                            l.position,
                            l.direction,
                            l.color,
                            l.intensity,
                            0.0,
                        ));
                    }
                }
            }
        }
        let ld = light_dir.normalize_or_zero();
        if ld.length_squared() > 1e-6 && ld.is_finite() {
            out.push(CpuGpLight::sun((-ld).to_array(), [1.0, 1.0, 1.0], 1.0));
        }
        for l in &offline_options.lights {
            let pos = [l.pos.x, l.pos.z, -l.pos.y];
            let dir = [l.dir.x, l.dir.z, -l.dir.y];
            let color = [l.color.x, l.color.y, l.color.z];
            match l.kind {
                render_cpu::ir::LightKind::Sun { .. } => {
                    out.push(CpuGpLight::sun(
                        [-dir[0], -dir[1], -dir[2]],
                        color,
                        l.power,
                    ));
                }
                render_cpu::ir::LightKind::Point { .. } => {
                    out.push(CpuGpLight::point(pos, color, l.power));
                }
                render_cpu::ir::LightKind::Spot { outer_angle_rad, .. } => {
                    out.push(CpuGpLight::spot(
                        pos,
                        dir,
                        color,
                        l.power,
                        outer_angle_rad.cos(),
                    ));
                }
                render_cpu::ir::LightKind::AreaRect { .. }
                | render_cpu::ir::LightKind::AreaDisk { .. } => {
                    out.push(CpuGpLight::spot(pos, dir, color, l.power, 0.0));
                }
            }
        }
        out
    }
}

fn gp_blend_to_cpu(
    blend: crate::grease_pencil::GpBlendMode,
    is_onion: bool,
) -> render_cpu::cpu::gp::CpuGpBlendMode {
    use render_cpu::cpu::gp::CpuGpBlendMode;
    if is_onion {
        return CpuGpBlendMode::Regular;
    }
    match blend {
        crate::grease_pencil::GpBlendMode::None => CpuGpBlendMode::Regular,
        crate::grease_pencil::GpBlendMode::Divide => CpuGpBlendMode::Divide,
        crate::grease_pencil::GpBlendMode::Multiply => CpuGpBlendMode::Multiply,
        crate::grease_pencil::GpBlendMode::Add => CpuGpBlendMode::Add,
        crate::grease_pencil::GpBlendMode::Subtract => CpuGpBlendMode::Subtract,
        crate::grease_pencil::GpBlendMode::HardLight => CpuGpBlendMode::HardLight,
    }
}

fn build_cpu_gp_segments_and_fills(
    strokes: &[EvaluatedGpStroke],
    styles: &BTreeMap<String, crate::grease_pencil::GpMaterialStyle>,
    onion: &BTreeMap<String, crate::grease_pencil::GpOnionSettings>,
) -> (
    Vec<render_cpu::cpu::gp::CpuGpFillEx>,
    Vec<render_cpu::cpu::gp::CpuGpSegmentEx>,
) {
    use render_cpu::cpu::gp::{
        CpuGpCornerType, CpuGpDotShape, CpuGpFillEx, CpuGpFillStyle, CpuGpFillTriangle,
        CpuGpSegmentEx,
    };
    let fills_gpu = crate::grease_pencil::evaluated_gp_fill_vertices(strokes, styles, onion);
    let cpu_fills: Vec<CpuGpFillEx> = fills_gpu
        .chunks_exact(3)
        .map(|tri| {
            let flags = tri[0].normal_flags[3] as u32;
            let fill_style = match tri[0].uv_grad[2].round() as u32 {
                render_gpu::gp_strokes::GP_FILL_STYLE_GRADIENT_LINEAR => {
                    CpuGpFillStyle::LinearGradient
                }
                render_gpu::gp_strokes::GP_FILL_STYLE_GRADIENT_RADIAL => {
                    CpuGpFillStyle::RadialGradient
                }
                render_gpu::gp_strokes::GP_FILL_STYLE_TEXTURE => CpuGpFillStyle::Texture,
                _ => CpuGpFillStyle::Solid,
            };
            CpuGpFillEx {
                tri: CpuGpFillTriangle {
                    p0: [tri[0].pos[0], tri[0].pos[1], tri[0].pos[2]],
                    p1: [tri[1].pos[0], tri[1].pos[1], tri[1].pos[2]],
                    p2: [tri[2].pos[0], tri[2].pos[1], tri[2].pos[2]],
                    color: tri[0].color,
                    holdout: (flags & render_gpu::gp_strokes::GP_FILL_HOLDOUT) != 0,
                },
                depth_order_3d: (flags & render_gpu::gp_strokes::GP_FILL_ORDER3D) != 0,
                use_lights: (flags & render_gpu::gp_strokes::GP_FILL_USE_LIGHTS) != 0,
                uv0: [tri[0].uv_grad[0], tri[0].uv_grad[1]],
                uv1: [tri[1].uv_grad[0], tri[1].uv_grad[1]],
                uv2: [tri[2].uv_grad[0], tri[2].uv_grad[1]],
                fill_style,
                mix_factor: tri[0].uv_grad[3],
                mix_color: tri[0].mix_color,
                grad_end: tri[0].grad_end,
                tex_clamp: (flags & render_gpu::gp_strokes::GP_FILL_TEX_CLAMP) != 0,
            }
        })
        .collect();

    let mut cpu_segs = Vec::new();
    for (si, ev) in strokes.iter().enumerate() {
        let segs_gpu = crate::grease_pencil::evaluated_gp_segments(
            std::slice::from_ref(ev),
            styles,
            onion,
        );
        if segs_gpu.is_empty() {
            continue;
        }
        let stroke = &ev.stroke;
        let hardness = (1.0 - stroke.softness).clamp(0.0, 1.0);
        let start_cap_flat = stroke.start_cap == crate::grease_pencil::GpCapType::Flat;
        let end_cap_flat = stroke.end_cap == crate::grease_pencil::GpCapType::Flat;
        let (corner_type, miter_limit) = match stroke.corner_type {
            crate::grease_pencil::GpCornerType::Round => (CpuGpCornerType::Round, 0.5),
            crate::grease_pencil::GpCornerType::Bevel => (CpuGpCornerType::Bevel, 0.5),
            crate::grease_pencil::GpCornerType::Sharp => (
                CpuGpCornerType::Sharp,
                stroke.miter_angle_deg.clamp(0.0, 179.9).to_radians().cos(),
            ),
        };
        let stroke_id = (si as u32).saturating_add(1);
        for (ki, s) in segs_gpu.iter().enumerate() {
            let dot_shape = if (s.flags & render_gpu::gp_strokes::GP_STROKE_ALIGNMENT) != 0 {
                if (s.flags & render_gpu::gp_strokes::GP_STROKE_DOTS) != 0 {
                    CpuGpDotShape::Dot
                } else {
                    CpuGpDotShape::Square
                }
            } else {
                CpuGpDotShape::Line
            };
            let pt = stroke.points.get(ki).or_else(|| stroke.points.first());
            let aspect_ratio = pt.map_or(1.0, |p| p.aspect_ratio.max(1e-3));
            let uv_rotation = pt.map_or(0.0, |p| p.uv_rotation);
            let a = [s.p1[0], s.p1[1], s.p1[2]];
            let b = [s.p2[0], s.p2[1], s.p2[2]];
            let radius_a = s.p1[3].abs();
            let radius_b = if dot_shape != CpuGpDotShape::Line {
                radius_a
            } else {
                s.p2[3].abs()
            };
            let prev_a = if (s.flags & render_gpu::gp_strokes::GP_SEGMENT_START) != 0 {
                None
            } else {
                Some([s.p0[0], s.p0[1], s.p0[2]])
            };
            let next_b = if (s.flags & render_gpu::gp_strokes::GP_SEGMENT_END) != 0 {
                None
            } else {
                Some([s.p3[0], s.p3[1], s.p3[2]])
            };
            cpu_segs.push(CpuGpSegmentEx {
                a,
                b,
                prev_a,
                next_b,
                color_a: [
                    s.col1[0],
                    s.col1[1],
                    s.col1[2],
                    (s.col1[3] * s.strength[0].abs()).clamp(0.0, 1.0),
                ],
                color_b: [
                    s.col2[0],
                    s.col2[1],
                    s.col2[2],
                    (s.col2[3] * s.strength[1].abs()).clamp(0.0, 1.0),
                ],
                radius_a,
                radius_b,
                holdout: (s.flags & render_gpu::gp_strokes::GP_STROKE_HOLDOUT) != 0,
                depth_order_3d: (s.flags & render_gpu::gp_strokes::GP_STROKE_ORDER3D) != 0,
                hardness,
                aspect_ratio,
                uv_rotation,
                start_cap_flat,
                end_cap_flat,
                corner_type,
                miter_limit,
                dot_shape,
                use_lights: (s.flags & render_gpu::gp_strokes::GP_STROKE_USE_LIGHTS) != 0,
                stroke_id,
                uv_u: s.uv_u,
                textured: (s.flags & render_gpu::gp_strokes::GP_STROKE_TEXTURE) != 0,
                tex_mix: f32::from_bits(s._pad[0]),
            });
        }
    }
    (cpu_fills, cpu_segs)
}

fn build_cpu_gp_ndc_depth(
    out: &render_cpu::cpu::RenderOutput,
    camera: &Camera3D,
    vp: Mat4,
    width: u32,
    height: u32,
    path_traced: bool,
) -> Option<Vec<f32>> {
    let npx = (width as usize).saturating_mul(height as usize);
    if out.buffers.depth.len() < npx {
        return None;
    }
    let is_ortho = camera
        .ortho_height
        .is_some_and(|v| v.is_finite() && v > 0.0);
    let near = camera.near.max(1e-4);
    let far = camera.far.max(near + 1e-3);
    let mut ndc_depth = vec![f32::INFINITY; npx];
    for i in 0..npx {
        let d = out.buffers.depth[i];
        if !d.is_finite() {
            continue;
        }
        if path_traced && i < out.buffers.position.len() && i < out.buffers.obj_id.len() && out.buffers.obj_id[i] != 0 {
            let p = out.buffers.position[i];
            let clip = vp * glam::Vec4::new(p.x, p.z, -p.y, 1.0);
            if clip.w > 1e-5 {
                ndc_depth[i] = (clip.z / clip.w).clamp(0.0, 1.0);
            }
        } else if is_ortho {
            ndc_depth[i] = ((d - near) / (far - near)).clamp(0.0, 1.0);
        } else {
            ndc_depth[i] = ((far / (far - near)) * (1.0 - near / d.max(near))).clamp(0.0, 1.0);
        }
    }
    Some(ndc_depth)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jolteon_cpu_gp_rasterize_ex_multi_mask_and_flat_caps() {
        use crate::grease_pencil::{
            GpCapType, GpLayer, GpLayerMask, GpPoint, GpStroke, GreasePencilDatablock,
        };

        let cam = Camera3D {
            eye: Vec3::new(0.0, 0.0, 3.0),
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov_deg: 38.0,
            ..Default::default()
        };
        let sun = Vec3::new(0.0, 0.0, 1.0);
        let w = 64u32;
        let h = 64u32;

        // 1. Flat caps vs Round caps through `JolteonCpu` (`rasterize_gp_layers_rgba_ex`).
        let render_caps = |cap: GpCapType| {
            let mut scene = UnifiedScene::from_forma_script(
                "gp_cpu_caps",
                Some("a = box(0.005, 0.005, 0.005)"),
            )
            .expect("scene");
            let mut layer = GpLayer::new("ink");
            let mut p0 = GpPoint::new(-0.35, 0.0, 0.0);
            p0.radius = 0.15;
            p0.color = [0.0, 1.0, 0.0, 1.0];
            let mut p1 = GpPoint::new(0.35, 0.0, 0.0);
            p1.radius = 0.15;
            p1.color = [0.0, 1.0, 0.0, 1.0];
            let mut s = GpStroke::new(vec![p0, p1]);
            s.start_cap = cap;
            s.end_cap = cap;
            layer.add_stroke(0, s);
            let mut db = GreasePencilDatablock::new("hero");
            db.add_layer(layer);
            scene.register_grease_pencil(db);
            let (_, rgba, _) = scene
                .render_frame_with_backend_raw_ex(
                    RenderBackend::JolteonCpu {
                        path_traced: false,
                        spp: 1,
                    },
                    None,
                    w,
                    h,
                    &cam,
                    0.0,
                    [0.0, 0.0, 0.0, 0.0],
                    sun,
                    &Default::default(),
                )
                .expect("cpu render");
            rgba
        };
        let round_rgba = render_caps(GpCapType::Round);
        let flat_rgba = render_caps(GpCapType::Flat);
        // x = -0.43 (col ~19, row 32) is outside [-0.35, 0.35] but within radius 0.15.
        let cap_ext_px = (32 * 64 + 19) * 4;
        assert!(
            round_rgba[cap_ext_px + 3] > 180 && round_rgba[cap_ext_px + 1] > 180,
            "round cap extends past start endpoint: {:?}",
            &round_rgba[cap_ext_px..cap_ext_px + 4]
        );
        assert_eq!(
            flat_rgba[cap_ext_px + 3],
            0,
            "flat cap must clip cleanly at start endpoint: {:?}",
            &flat_rgba[cap_ext_px..cap_ext_px + 4]
        );

        // 2. Multi-mask (non-inverted band + inverted punch-out) through `JolteonCpu`.
        let mut scene = UnifiedScene::from_forma_script(
            "gp_cpu_multimask",
            Some("a = box(0.005, 0.005, 0.005)"),
        )
        .expect("scene");
        let mut ink = GpLayer::new("ink");
        let mut s0 = GpPoint::new(-0.5, 0.0, 0.0);
        s0.radius = 0.12;
        s0.color = [1.0, 0.0, 0.0, 1.0];
        let mut s1 = GpPoint::new(0.5, 0.0, 0.0);
        s1.radius = 0.12;
        s1.color = [1.0, 0.0, 0.0, 1.0];
        ink.add_stroke(0, GpStroke::new(vec![s0, s1]));
        ink.masks.push(GpLayerMask {
            layer_name: "band".to_string(),
            invert: false,
            hide: true,
        });
        ink.masks.push(GpLayerMask {
            layer_name: "punch".to_string(),
            invert: true,
            hide: true,
        });

        let mut band = GpLayer::new("band");
        band.hide = true;
        let mut b0 = GpPoint::new(0.0, 0.0, -0.5);
        b0.radius = 0.28;
        let mut b1 = GpPoint::new(0.0, 0.0, 0.5);
        b1.radius = 0.28;
        band.add_stroke(0, GpStroke::new(vec![b0, b1]));

        let mut punch = GpLayer::new("punch");
        punch.hide = true;
        let mut m0 = GpPoint::new(0.14, 0.0, -0.5);
        m0.radius = 0.08;
        let mut m1 = GpPoint::new(0.14, 0.0, 0.5);
        m1.radius = 0.08;
        punch.add_stroke(0, GpStroke::new(vec![m0, m1]));

        let mut db = GreasePencilDatablock::new("hero");
        db.add_layer(ink);
        db.add_layer(band);
        db.add_layer(punch);
        scene.register_grease_pencil(db);

        let (_, mask_rgba, _) = scene
            .render_frame_with_backend_raw_ex(
                RenderBackend::JolteonCpu {
                    path_traced: false,
                    spp: 1,
                },
                None,
                w,
                h,
                &cam,
                0.0,
                [0.0, 0.0, 0.0, 0.0],
                sun,
                &Default::default(),
            )
            .expect("cpu multimask render");

        let punched_right = (32 * 64 + 36) * 4; // x ≈ +0.145 (inside band & inside punch, clear of origin box)
        let allowed_left = (32 * 64 + 27) * 4; // x ≈ -0.145 (inside band, outside punch)
        let outside_right = (32 * 64 + 45) * 4; // x ≈ +0.436 (outside band)
        assert_eq!(
            mask_rgba[punched_right + 3],
            0,
            "inverted mask 2 must punch out x=+0.14 pixel"
        );
        assert!(
            mask_rgba[allowed_left] > 180 && mask_rgba[allowed_left + 3] > 180,
            "pixel inside band and outside punch must remain red: {:?}",
            &mask_rgba[allowed_left..allowed_left + 4]
        );
        assert_eq!(
            mask_rgba[outside_right + 3],
            0,
            "pixel outside band mask 1 must be clipped"
        );
    }

    #[test]
    fn gpu_gp_shader_fx_and_compositor_aov_pass_wire_end_to_end() {
        use crate::compositor::{
            AovChannel, CompositorDag, DagLink, DagNode, DagNodeKind, ViewportCompositorMode,
        };
        use crate::grease_pencil::{
            fx::GpFlipAxis, GpLayer, GpPoint, GpShaderFx, GpShaderFxEntry, GpShaderFxStack,
            GpStroke, GreasePencilDatablock,
        };

        let mut scene =
            UnifiedScene::from_forma_script("gp_fx_gpu", Some("a = box(0.01, 0.01, 0.01)"))
                .expect("scene");
        let mut layer = GpLayer::new("ink");
        // Stroke placed in right half (x = +0.35 in Z-up -> right side of frame).
        let mut p0 = GpPoint::new(0.35, 0.0, -0.35);
        p0.radius = 0.08;
        p0.color = [0.0, 1.0, 0.0, 1.0];
        let mut p1 = GpPoint::new(0.35, 0.0, 0.35);
        p1.radius = 0.08;
        p1.color = [0.0, 1.0, 0.0, 1.0];
        layer.add_stroke(0, GpStroke::new(vec![p0, p1]));

        let mut db = GreasePencilDatablock::new("hero");
        db.add_layer(layer);
        scene.register_grease_pencil(db);

        let mut renderer = render_gpu::RigRenderer::new().expect("wgpu renderer");
        renderer.set_render_profile(render_gpu::RenderProfile::NprV3);
        let cam = Camera3D {
            eye: Vec3::new(0.0, 0.0, 3.0),
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov_deg: 38.0,
            ..Default::default()
        };
        let sun = Vec3::new(0.0, 0.0, 1.0);
        let (_, base) = scene
            .render_frame_rgba(&mut renderer, 64, 64, &cam, 0.0, [0.0, 0.0, 0.0, 0.0], sun)
            .expect("base gpu render");

        // Enable image-space horizontal Flip FX -> stroke flips to left half of image.
        scene
            .grease_pencil_datablocks
            .get_mut("hero")
            .unwrap()
            .shader_fx = GpShaderFxStack {
            effects: vec![GpShaderFxEntry {
                effect: GpShaderFx::Flip { axis: GpFlipAxis::X },
                enabled: true,
            }],
        };
        let (_, flipped) = scene
            .render_frame_rgba(&mut renderer, 64, 64, &cam, 0.0, [0.0, 0.0, 0.0, 0.0], sun)
            .expect("flipped gpu render");
        let left_px = (32 * 64 + 21) * 4;
        let right_px = (32 * 64 + 43) * 4;
        assert!(base[right_px + 1] > 180, "base stroke renders on right: {:?}", &base[right_px..right_px + 4]);
        assert!(flipped[left_px + 1] > 180, "Flip FX must move stroke to left: {:?}", &flipped[left_px..left_px + 4]);
        assert_eq!(flipped[right_px + 3], 0, "Flip FX must clear right side");

        // Clearing shader_fx must restore baseline cleanly (no stale FX).
        scene
            .grease_pencil_datablocks
            .get_mut("hero")
            .unwrap()
            .shader_fx = GpShaderFxStack::default();
        let (_, restored) = scene
            .render_frame_rgba(&mut renderer, 64, 64, &cam, 0.0, [0.0, 0.0, 0.0, 0.0], sun)
            .expect("restored gpu render");
        assert_eq!(restored, base, "clearing shader_fx restores base frame");

        scene.compositor_viewport_mode = ViewportCompositorMode::Always;
        // CompositorDag requesting AovChannel::GreasePencil receives GP-only pass.
        scene.compositor_dag = Some(CompositorDag {
            nodes: vec![
                DagNode {
                    id: "gp".to_string(),
                    kind: DagNodeKind::AovImageInput {
                        channel: AovChannel::GreasePencil,
                    },
                },
                DagNode {
                    id: "out".to_string(),
                    kind: DagNodeKind::Viewer,
                },
            ],
            links: vec![DagLink {
                from_node: "gp".to_string(),
                from_socket: "image".to_string(),
                to_node: "out".to_string(),
                to_socket: "image".to_string(),
            }],
        });
        let (_, dag_rgba, _) = scene
            .render_frame_with_backend(
                RenderBackend::AetheriaWgpu,
                Some(&mut renderer),
                64,
                64,
                &cam,
                0.0,
                [0.2, 0.2, 0.2, 1.0],
                sun,
            )
            .expect("dag gp aov");
        assert_eq!(dag_rgba[3], 0, "GP AOV background stays transparent even with gray clear_color");
        assert!(dag_rgba[right_px + 1] > 180, "GP AOV contains stroke");
    }

    #[test]
    fn mat02_ren07_production_wgsl_gpu_registration_and_jolteon_aov_passes() {
        use crate::compositor::{
            AovChannel, CompositorDag, DagLink, DagNode, DagNodeKind, ViewportCompositorMode,
        };
        let mut scene = UnifiedScene::from_forma_script(
            "mat02_ren07",
            Some("hero = box(0.8, 0.8, 0.8) | uv() | mat(name=\"hero_mat\", color=(0.7, 0.3, 0.2))"),
        )
        .unwrap();
        let mat_doc = r#"{
          "version": 1,
          "materials": {
            "hero_mat": {
              "version": 1,
              "params": {},
              "nodes": {
                "uv": { "op": "uv_map" },
                "m": { "op": "mapping", "vector": "uv", "location": [0.1, 0.0, 0.0], "scale": [1.0, 1.0, 1.0] },
                "g": { "op": "gradient_texture", "coord": "m", "kind": "linear" }
              },
              "outputs": { "base_color": "g", "roughness": 0.4, "metallic": 0.0, "height": 0.0, "ao": 1.0 }
            }
          },
          "bindings": [{ "select": { "part": "hero" }, "material": "hero_mat" }]
        }"#;
        scene.set_material_doc(mat_doc).unwrap();
        scene.bake_materials().unwrap();
        let wgsl = scene
            .compiled_wgsl_materials
            .get("hero")
            .expect("MAT-02: bake_materials must compile WGSL for production material graph");
        assert!(wgsl.contains("fn eval_graph"));

        let mut renderer = RigRenderer::new().expect("gpu renderer");
        let gpu_eval = renderer
            .evaluate_material_wgsl_rgba(wgsl, 8, 8)
            .expect("MAT-02: GPU compute execution of MaterialGraph WGSL");
        assert_eq!(gpu_eval.len(), 8 * 8 * 4);
        assert!(gpu_eval[0] != gpu_eval[7 * 4], "gradient varies horizontally: {:?}", &gpu_eval[..8]);

        let cam = Camera3D::default();
        let sun = Vec3::new(0.4, 0.8, 0.6).normalize();
        let _ = scene
            .render_frame_rgba(&mut renderer, 32, 32, &cam, 0.0, [0.1, 0.1, 0.1, 1.0], sun)
            .unwrap();
        assert!(renderer.has_compiled_material_wgsl("hero"), "render_frame_rgba must register WGSL module on GPU");

        scene.compositor_viewport_mode = ViewportCompositorMode::Always;
        scene.compositor_dag = Some(CompositorDag {
            nodes: vec![
                DagNode {
                    id: "obj".to_string(),
                    kind: DagNodeKind::AovImageInput {
                        channel: AovChannel::ObjectMask,
                    },
                },
                DagNode {
                    id: "out".to_string(),
                    kind: DagNodeKind::Viewer,
                },
            ],
            links: vec![DagLink {
                from_node: "obj".to_string(),
                from_socket: "image".to_string(),
                to_node: "out".to_string(),
                to_socket: "image".to_string(),
            }],
        });
        let (_, cpu_aov_rgba, _) = scene
            .render_frame_with_backend(
                RenderBackend::JolteonCpu { path_traced: false, spp: 1 },
                None,
                32,
                32,
                &cam,
                0.0,
                [0.0, 0.0, 0.0, 1.0],
                sun,
            )
            .expect("REN-07: JolteonCpu ObjectMask AOV must feed CompositorDag");
        assert!(
            cpu_aov_rgba.chunks_exact(4).any(|px| px[0] > 0),
            "ObjectMask AOV must capture non-zero object ID pixels"
        );
    }
}

/// Converts GPU G-buffer readback targets into named compositor AOV `FloatImage` passes (`REN-07`).
pub fn build_dag_aov_passes_from_gpu(
    gbuf: &render_gpu::GpuPassBuffers,
) -> BTreeMap<String, crate::compositor::FloatImage> {
    let w = gbuf.width;
    let h = gbuf.height;
    let n = (w as usize) * (h as usize);
    let mut depth_data = Vec::with_capacity(n * 4);
    let mut normal_data = Vec::with_capacity(n * 4);
    let mut obj_data = Vec::with_capacity(n * 4);
    let mut albedo_data = Vec::with_capacity(n * 4);
    let rad = gbuf.scene_rad.max(1e-3);
    for i in 0..n {
        let z = gbuf.normalized_z.get(i).copied().unwrap_or(1.0).clamp(0.0, 1.0) * rad;
        depth_data.extend_from_slice(&[z, z, z, 1.0]);
        let nrm = gbuf.normal.get(i).copied().unwrap_or([0.0, 0.0, 0.0]);
        normal_data.extend_from_slice(&[nrm[0], nrm[1], nrm[2], 1.0]);
        let oid = gbuf.object_id.get(i).copied().unwrap_or(0) as f32;
        obj_data.extend_from_slice(&[oid, oid, oid, 1.0]);
        let alb = gbuf.albedo.get(i).copied().unwrap_or([0, 0, 0, 255]);
        albedo_data.extend_from_slice(&[
            alb[0] as f32 / 255.0,
            alb[1] as f32 / 255.0,
            alb[2] as f32 / 255.0,
            alb[3] as f32 / 255.0,
        ]);
    }
    let mut out = BTreeMap::new();
    out.insert("Depth".into(), crate::compositor::FloatImage { width: w, height: h, data: depth_data });
    out.insert("Normal".into(), crate::compositor::FloatImage { width: w, height: h, data: normal_data });
    out.insert("ObjectMask".into(), crate::compositor::FloatImage { width: w, height: h, data: obj_data });
    out.insert("Albedo".into(), crate::compositor::FloatImage { width: w, height: h, data: albedo_data });
    out
}

/// Converts offline Jolteon `RenderBuffers` into named compositor AOV `FloatImage` passes (`REN-07`).
pub fn build_dag_aov_passes_from_jolteon(
    buf: &render_cpu::cpu::postfx::RenderBuffers,
) -> BTreeMap<String, crate::compositor::FloatImage> {
    let w = buf.width;
    let h = buf.height;
    let n = (w as usize) * (h as usize);
    let mut depth_data = Vec::with_capacity(n * 4);
    let mut normal_data = Vec::with_capacity(n * 4);
    let mut obj_data = Vec::with_capacity(n * 4);
    let mut spec_data = Vec::with_capacity(n * 4);
    for i in 0..n {
        let raw_z = buf.depth.get(i).copied().unwrap_or(f32::INFINITY);
        let z = if raw_z.is_finite() { raw_z } else { 1000.0 };
        depth_data.extend_from_slice(&[z, z, z, 1.0]);
        let nrm = buf.normal.get(i).copied().unwrap_or(render_cpu::ir::Vec3::ZERO);
        normal_data.extend_from_slice(&[nrm.x, nrm.y, nrm.z, 1.0]);
        let oid = buf.obj_id.get(i).copied().unwrap_or(0) as f32;
        obj_data.extend_from_slice(&[oid, oid, oid, 1.0]);
        let spec_w = 1.0 - buf.roughness.get(i).copied().unwrap_or(0.5).clamp(0.0, 1.0);
        spec_data.extend_from_slice(&[spec_w, spec_w, spec_w, 1.0]);
    }
    let mut out = BTreeMap::new();
    out.insert("Depth".into(), crate::compositor::FloatImage { width: w, height: h, data: depth_data });
    out.insert("Normal".into(), crate::compositor::FloatImage { width: w, height: h, data: normal_data });
    out.insert("ObjectMask".into(), crate::compositor::FloatImage { width: w, height: h, data: obj_data });
    out.insert("Specular".into(), crate::compositor::FloatImage { width: w, height: h, data: spec_data });
    out
}
