//! Per-frame uniform packing, render passes, and RGBA readback.
use super::prelude::*;
use super::*;

impl RigRenderer {
    /// K-REN20: reads back the most recent NprV3 frame's G-buffer passes
    /// (normal, albedo, object-id, normalized depth) at output resolution.
    /// Call after `render_frame_rgba` with `RenderProfile::NprV3`.
    pub fn readback_gbuffer_passes(&mut self) -> Result<crate::gbuffer_pass::GpuPassBuffers, String> {
        self.gbuffer.readback_passes(&self.device, &self.queue)
    }

    /// K-REN2: renders a triangle soup with the GPU wavefront path tracer.
    /// Triangles are in renderer world space (Y-up, camera `Camera3D`).
    #[allow(clippy::too_many_arguments)]
    pub fn render_wavefront_rgba(
        &mut self,
        tris: &[crate::pipeline::wavefront::WavefrontTriangle],
        camera: &Camera3D,
        width: u32,
        height: u32,
        spp: u32,
        seed: u32,
        params: &crate::pipeline::wavefront::WavefrontRenderParams,
    ) -> Result<Vec<u8>, String> {
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err(format!("[CHECK] wavefront size {width}x{height} outside 1..=8192"));
        }
        self.gbuffer.render_wavefront(&self.device, &self.queue, tris, camera, width, height, spp, seed, params)
    }

    /// Renders `items` into a tightly packed `width * height * 4` RGBA8 byte vector.
    pub fn render_frame_rgba(
        &mut self,
        width: u32,
        height: u32,
        clear_color: [f32; 4],
        light_dir: Vec3,
        camera: &Camera3D,
        items: &[DrawItem],
    ) -> Result<Vec<u8>, String> {
        let width = width.max(16);
        let height = height.max(16);

        let is_v2 = self.render_profile == RenderProfile::NprV2;
        if self.render_profile != RenderProfile::NprV3 {
            self.ensure_targets(width, height);
        }
        let use_v2_samplers = self.render_profile != RenderProfile::Legacy;
        for item in items {
            if item.normal_texture_key.is_some()
                || item.orm_texture_key.is_some()
                || item.emissive_texture_key.is_some()
                || item.height_texture_key.is_some()
            {
                let key = (
                    item.texture_key,
                    item.normal_texture_key,
                    item.orm_texture_key,
                    item.emissive_texture_key,
                    item.height_texture_key,
                    use_v2_samplers,
                );
                if !self.material_bgs.contains_key(&key) {
                    let a_view = item
                        .texture_key
                        .and_then(|k| self.textures.get(&k))
                        .map(|t| &t.view)
                        .unwrap_or(&self.default_albedo_view);
                    let n_view = item
                        .normal_texture_key
                        .and_then(|k| self.textures.get(&k))
                        .map(|t| &t.view)
                        .unwrap_or(&self.default_normal_view);
                    let o_view = item
                        .orm_texture_key
                        .and_then(|k| self.textures.get(&k))
                        .map(|t| &t.view)
                        .unwrap_or(&self.default_orm_view);
                    let e_view = item
                        .emissive_texture_key
                        .and_then(|k| self.textures.get(&k))
                        .map(|t| &t.view)
                        .unwrap_or(&self.default_emissive_view);
                    let h_view = item
                        .height_texture_key
                        .and_then(|k| self.textures.get(&k))
                        .map(|t| &t.view)
                        .unwrap_or(&self.default_height_view);
                    let a_samp = if use_v2_samplers {
                        &self.sampler_v2
                    } else {
                        &self.sampler_legacy
                    };
                    let bg = Self::create_material_bind_group(
                        &self.device,
                        &self.tex_bgl,
                        a_view,
                        a_samp,
                        n_view,
                        o_view,
                        e_view,
                        h_view,
                        &self.data_sampler,
                    );
                    self.material_bgs.insert(key, bg);
                }
            }
        }

        let item_bgs: Vec<&wgpu::BindGroup> = items
            .iter()
            .map(|item| {
                if item.normal_texture_key.is_some()
                    || item.orm_texture_key.is_some()
                    || item.emissive_texture_key.is_some()
                    || item.height_texture_key.is_some()
                {
                    let key = (
                        item.texture_key,
                        item.normal_texture_key,
                        item.orm_texture_key,
                        item.emissive_texture_key,
                        item.height_texture_key,
                        use_v2_samplers,
                    );
                    if let Some(bg) = self.material_bgs.get(&key) {
                        return bg;
                    }
                }
                item.texture_key
                    .and_then(|k| self.textures.get(&k))
                    .map(|t| {
                        if use_v2_samplers {
                            &t.bind_group_v2
                        } else {
                            &t.bind_group_legacy
                        }
                    })
                    .unwrap_or(if use_v2_samplers {
                        &self.default_tex_bg_v2
                    } else {
                        &self.default_tex_bg_legacy
                    })
            })
            .collect();

        let l_norm = light_dir.normalize_or_zero();
        let l_dir = if l_norm.length_squared() > 1e-6 {
            l_norm
        } else {
            Vec3::new(0.5, 0.8, 0.5).normalize()
        };
        let shadow_eye = camera.target + l_dir * 6.5;
        let shadow_up = if l_dir.y.abs() > 0.96 {
            Vec3::Z
        } else {
            Vec3::Y
        };
        let light_view = Mat4::look_at_rh(shadow_eye, camera.target, shadow_up);
        let light_proj = Mat4::orthographic_rh(-2.6, 2.6, -2.6, 2.6, 0.2, 16.0);
        let light_vp = light_proj * light_view;

        if self.render_profile == RenderProfile::NprV3 {
            let aspect = width as f32 / height as f32;
            let frame_u = FrameUniform {
                view_proj: camera.view_proj(aspect).to_cols_array_2d(),
                camera_pos: [camera.eye.x, camera.eye.y, camera.eye.z, 2.0],
                light_dir: [l_dir.x, l_dir.y, l_dir.z, self.painterly_strength],
                fog_color: clear_color,
                light_view_proj: light_vp.to_cols_array_2d(),
            };
            let frame_buf = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("rig-shadow-frame-ubuf"),
                    contents: bytemuck::bytes_of(&frame_u),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
            let shadow_frame_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("rig-shadow-frame-bg"),
                layout: &self.shadow_frame_bgl,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buf.as_entire_binding(),
                }],
            });
            return self.gbuffer.render_nprv3(
                &self.device,
                &self.queue,
                &self.shadow_depth_pipeline,
                &self.shadow_depth_nocull_pipeline,
                &self.shadow_frame_bgl,
                &shadow_frame_bg,
                &self.shadow_map_view,
                &self.shadow_sampler,
                &self.default_tex_bg_v2,
                &self.meshes,
                &item_bgs,
                width,
                height,
                clear_color,
                l_dir,
                self.painterly_strength,
                camera,
                light_vp,
                self.npr_v3_settings.as_ref(),
                items,
            );
        }

        let aspect = width as f32 / height as f32;
        let frame_u = FrameUniform {
            view_proj: camera.view_proj(aspect).to_cols_array_2d(),
            camera_pos: [
                camera.eye.x,
                camera.eye.y,
                camera.eye.z,
                if is_v2 { 2.0 } else { 1.0 },
            ],
            light_dir: [l_dir.x, l_dir.y, l_dir.z, self.painterly_strength],
            fog_color: clear_color,
            light_view_proj: light_vp.to_cols_array_2d(),
        };
        let frame_buf = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("rig-frame-ubuf"),
                contents: bytemuck::bytes_of(&frame_u),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let frame_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rig-frame-bg"),
            layout: &self.frame_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.shadow_map_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.shadow_sampler),
                },
            ],
        });

        let shadow_frame_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rig-shadow-frame-bg"),
            layout: &self.shadow_frame_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: frame_buf.as_entire_binding(),
            }],
        });

        let align = self
            .device
            .limits()
            .min_uniform_buffer_offset_alignment
            .max(256) as usize;
        let obj_size = std::mem::size_of::<ObjectUniform>();
        let stride = ((obj_size + align - 1) / align) * align;
        let total_items = items.len().max(1);
        let mut obj_bytes = vec![0u8; total_items * stride];
        for (i, item) in items.iter().enumerate() {
            let use_tex =
                if matches!(item.kind, DrawKind::CutoutPart(_)) && item.texture_key.is_some() {
                    3.0
                } else if matches!(item.kind, DrawKind::MToon | DrawKind::MToonNoOutline)
                    && item.texture_key.is_some()
                {
                    2.0
                } else if matches!(item.kind, DrawKind::FacePatch | DrawKind::Backdrop25d)
                    && item.texture_key.is_some()
                {
                    1.0
                } else {
                    0.0
                };
            let has_n = if item.normal_texture_key.is_some() {
                1.0
            } else {
                0.0
            };
            let has_o = if item.orm_texture_key.is_some() {
                1.0
            } else {
                0.0
            };
            let has_e = if item.emissive_texture_key.is_some() {
                1.0
            } else {
                0.0
            };
            let has_h = if item.height_texture_key.is_some() {
                1.0
            } else {
                0.0
            };
            let u = ObjectUniform {
                model: item.model.to_cols_array_2d(),
                base_color: item.base_color,
                shadow_color: item.shadow_color,
                outline_color: item.outline_color,
                params: [
                    item.outline_width,
                    item.rim_strength,
                    use_tex,
                    item.fog_strength,
                ],
                rim_color: item.rim_color,
                mtoon_params: item.mtoon_params,
                uv_transform: item.uv_transform,
                material_flags: [has_n, item.normal_scale, item.ao_strength, has_o],
                emissive_factor: [
                    item.emissive_factor[0],
                    item.emissive_factor[1],
                    item.emissive_factor[2],
                    has_e,
                ],
                extra_material: [
                    has_h,
                    item.height_scale,
                    item.alpha_cutoff,
                    item.surface_mode as f32,
                ],
                pbr_factors: [
                    item.pbr_factors[0],
                    item.pbr_factors[1],
                    if item.alpha_blend {
                        1.0
                    } else {
                        item.pbr_factors[2]
                    },
                    item.pbr_factors[3],
                ],
                head_forward: item.head_forward,
            };
            let start = i * stride;
            obj_bytes[start..start + obj_size].copy_from_slice(bytemuck::bytes_of(&u));
        }
        let obj_buf = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("rig-obj-ubuf"),
                contents: &obj_bytes,
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let obj_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rig-obj-bg"),
            layout: &self.object_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &obj_buf,
                    offset: 0,
                    size: std::num::NonZeroU64::new(obj_size as u64),
                }),
            }],
        });

        let targets = self
            .targets
            .as_ref()
            .ok_or_else(|| "Render targets not initialized".to_string())?;

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("rig-encoder"),
            });

        // Pass 0 (NprV2 only): Render 2048x2048 directional shadow map for opaque solids
        if is_v2 {
            let mut spass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("rig-shadow-depth-pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_map_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            for ds in [false, true] {
                spass.set_pipeline(if ds {
                    &self.shadow_depth_nocull_pipeline
                } else {
                    &self.shadow_depth_pipeline
                });
                spass.set_bind_group(0, &shadow_frame_bg, &[]);
                for (i, item) in items.iter().enumerate() {
                    if item.alpha_blend
                        || item.double_sided != ds
                        || !matches!(
                            item.kind,
                            DrawKind::Toon | DrawKind::MToon | DrawKind::MToonNoOutline
                        )
                    {
                        continue;
                    }
                    if let Some(gm) = self.meshes.get(&item.mesh_key) {
                        spass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                        spass.set_bind_group(2, item_bgs[i], &[]);
                        spass.set_vertex_buffer(0, gm.vbuf.slice(..));
                        spass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                        spass.draw_indexed(0..gm.index_count, 0, 0..1);
                    }
                }
            }
        }

        let default_tbg = if is_v2 {
            &self.default_tex_bg_v2
        } else {
            &self.default_tex_bg_legacy
        };

        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("rig-main-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.msaa_view,
                    resolve_target: Some(&targets.resolve_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: clear_color[0] as f64,
                            g: clear_color[1] as f64,
                            b: clear_color[2] as f64,
                            a: clear_color[3] as f64,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });

            // 1. 2.5D Backdrop cards first (far background)
            rpass.set_pipeline(&self.shadow_25d_pipeline);
            rpass.set_bind_group(0, &frame_bg, &[]);
            for (i, item) in items.iter().enumerate() {
                if item.kind != DrawKind::Backdrop25d {
                    continue;
                }
                if let Some(gm) = self.meshes.get(&item.mesh_key) {
                    let tbg = item_bgs[i];
                    rpass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                    rpass.set_bind_group(2, tbg, &[]);
                    rpass.set_vertex_buffer(0, gm.vbuf.slice(..));
                    rpass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    rpass.draw_indexed(0..gm.index_count, 0, 0..1);
                }
            }

            // 2. Opaque Toon & MToon Anime textured solids (with & without outlines)
            for ds in [false, true] {
                rpass.set_pipeline(if ds {
                    &self.toon_nocull_pipeline
                } else {
                    &self.toon_pipeline
                });
                rpass.set_bind_group(0, &frame_bg, &[]);
                for (i, item) in items.iter().enumerate() {
                    if item.alpha_blend
                        || item.double_sided != ds
                        || !matches!(
                            item.kind,
                            DrawKind::Toon
                                | DrawKind::ToonNoOutline
                                | DrawKind::MToon
                                | DrawKind::MToonNoOutline
                        )
                    {
                        continue;
                    }
                    if let Some(gm) = self.meshes.get(&item.mesh_key) {
                        let tbg = item_bgs[i];
                        rpass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                        rpass.set_bind_group(2, tbg, &[]);
                        rpass.set_vertex_buffer(0, gm.vbuf.slice(..));
                        rpass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                        rpass.draw_indexed(0..gm.index_count, 0, 0..1);
                    }
                }
            }

            // 3. Inverted-hull ink outlines on Toon & MToon solids
            rpass.set_pipeline(&self.outline_pipeline);
            rpass.set_bind_group(0, &frame_bg, &[]);
            for (i, item) in items.iter().enumerate() {
                if item.alpha_blend
                    || !matches!(item.kind, DrawKind::Toon | DrawKind::MToon)
                    || item.outline_width <= 0.0002
                {
                    continue;
                }
                if let Some(gm) = self.meshes.get(&item.mesh_key) {
                    rpass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                    rpass.set_vertex_buffer(0, gm.vbuf.slice(..));
                    rpass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    rpass.draw_indexed(0..gm.index_count, 0, 0..1);
                }
            }

            // 4. Soft radial contact shadows on floor
            rpass.set_pipeline(&self.shadow_25d_pipeline);
            rpass.set_bind_group(0, &frame_bg, &[]);
            for (i, item) in items.iter().enumerate() {
                if item.kind != DrawKind::ContactShadow {
                    continue;
                }
                if let Some(gm) = self.meshes.get(&item.mesh_key) {
                    rpass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                    rpass.set_bind_group(2, default_tbg, &[]);
                    rpass.set_vertex_buffer(0, gm.vbuf.slice(..));
                    rpass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    rpass.draw_indexed(0..gm.index_count, 0, 0..1);
                }
            }

            // 5. Curved 2D face patches alpha-blended onto 3D heads
            rpass.set_pipeline(&self.face_pipeline);
            rpass.set_bind_group(0, &frame_bg, &[]);
            for (i, item) in items.iter().enumerate() {
                if item.kind != DrawKind::FacePatch {
                    continue;
                }
                if let Some(gm) = self.meshes.get(&item.mesh_key) {
                    let tbg = item_bgs[i];
                    rpass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                    rpass.set_bind_group(2, tbg, &[]);
                    rpass.set_vertex_buffer(0, gm.vbuf.slice(..));
                    rpass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    rpass.draw_indexed(0..gm.index_count, 0, 0..1);
                }
            }

            // 5b. Alpha-blended Toon / MToon meshes sorted back-to-front relative to camera (F-14)
            let mut blend_indices: Vec<(usize, f32)> = items
                .iter()
                .enumerate()
                .filter_map(|(i, item)| {
                    if !item.alpha_blend
                        || !matches!(
                            item.kind,
                            DrawKind::Toon
                                | DrawKind::ToonNoOutline
                                | DrawKind::MToon
                                | DrawKind::MToonNoOutline
                        )
                    {
                        return None;
                    }
                    let gm = self.meshes.get(&item.mesh_key)?;
                    let world_center = (item.model * gm.center.extend(1.0)).truncate();
                    let dist2 = world_center.distance_squared(camera.eye);
                    Some((i, dist2))
                })
                .collect();
            blend_indices.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            let mut active_ds: Option<bool> = None;
            for (i, _) in blend_indices {
                let item = &items[i];
                if active_ds != Some(item.double_sided) {
                    rpass.set_pipeline(if item.double_sided {
                        &self.toon_blend_nocull_pipeline
                    } else {
                        &self.toon_blend_pipeline
                    });
                    rpass.set_bind_group(0, &frame_bg, &[]);
                    active_ds = Some(item.double_sided);
                }
                if let Some(gm) = self.meshes.get(&item.mesh_key) {
                    let tbg = item_bgs[i];
                    rpass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                    rpass.set_bind_group(2, tbg, &[]);
                    rpass.set_vertex_buffer(0, gm.vbuf.slice(..));
                    rpass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    rpass.draw_indexed(0..gm.index_count, 0, 0..1);
                }
            }

            // 6. Double-sided 2.5D Cut-Out Puppet layers (GreasePencil-style z_order + back-to-front sort)
            let mut cutout_indices: Vec<(usize, i32, f32)> = items
                .iter()
                .enumerate()
                .filter_map(|(i, item)| {
                    if let DrawKind::CutoutPart(z_order) = item.kind {
                        let dist2 = item.model.w_axis.truncate().distance_squared(camera.eye);
                        Some((i, z_order, dist2))
                    } else {
                        None
                    }
                })
                .collect();
            if !cutout_indices.is_empty() {
                cutout_indices.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| b.2.total_cmp(&a.2)));
                rpass.set_pipeline(&self.cutout_pipeline);
                rpass.set_bind_group(0, &frame_bg, &[]);
                for (i, _, _) in cutout_indices {
                    let item = &items[i];
                    if let Some(gm) = self.meshes.get(&item.mesh_key) {
                        let tbg = item_bgs[i];
                        rpass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                        rpass.set_bind_group(2, tbg, &[]);
                        rpass.set_vertex_buffer(0, gm.vbuf.slice(..));
                        rpass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                        rpass.draw_indexed(0..gm.index_count, 0, 0..1);
                    }
                }
            }
        }

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &targets.resolve_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &targets.readback_buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(targets.padded_bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        self.queue.submit(std::iter::once(encoder.finish()));

        let slice = targets.readback_buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        self.device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .map_err(|e| format!("GPU readback channel error: {}", e))?
            .map_err(|e| format!("GPU readback map failed: {:?}", e))?;

        let mapped = slice.get_mapped_range();
        let row_bytes = (width * 4) as usize;
        let padded = targets.padded_bytes_per_row as usize;
        let mut rgba = vec![0u8; row_bytes * height as usize];
        for y in 0..height as usize {
            let src = &mapped[y * padded..y * padded + row_bytes];
            rgba[y * row_bytes..(y + 1) * row_bytes].copy_from_slice(src);
        }
        drop(mapped);
        targets.readback_buf.unmap();
        Ok(rgba)
    }

    /// Compiles and registers a MaterialGraph WGSL shader (`eval_graph(...) -> GraphOut`, `MAT-02`)
    /// onto the GPU device, validating it through `wgpu`/Naga and executing a compute entrypoint.
    pub fn register_material_wgsl(&mut self, name: &str, eval_graph_wgsl: &str) -> Result<(), String> {
        let wrapped = build_material_wgsl_compute_wrapper(eval_graph_wgsl)?;
        let module = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(name),
            source: wgpu::ShaderSource::Wgsl(wrapped.into()),
        });
        let bgl = self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mat-wgsl-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let pl = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mat-wgsl-pl"),
            bind_group_layouts: &[&bgl],
            push_constant_ranges: &[],
        });
        let _pipeline = self.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(name),
            layout: Some(&pl),
            module: &module,
            entry_point: Some("main_eval"),
            compilation_options: Default::default(),
            cache: None,
        });
        self.compiled_wgsl_materials.insert(name.to_string(), module);
        Ok(())
    }

    pub fn has_compiled_material_wgsl(&self, name: &str) -> bool {
        self.compiled_wgsl_materials.contains_key(name)
    }

    pub fn compiled_wgsl_material_count(&self) -> usize {
        self.compiled_wgsl_materials.len()
    }

    /// Evaluates a `compile_graph_wgsl` shader directly on the GPU into an sRGB RGBA8 buffer (`MAT-02`).
    pub fn evaluate_material_wgsl_rgba(
        &self,
        eval_graph_wgsl: &str,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, String> {
        self.evaluate_material_wgsl_with_textures_rgba(eval_graph_wgsl, &[], width, height)
    }

    /// Evaluates a `compile_graph_wgsl_with_textures` shader on the GPU with `@group(1)` `Rgba32Float` textures (`MAT-02`/`MAT-03`).
    pub fn evaluate_material_wgsl_with_textures_rgba(
        &self,
        eval_graph_wgsl: &str,
        textures: &[(u32, u32, &[[f32; 4]])],
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, String> {
        use wgpu::util::DeviceExt;
        let w = width.max(1);
        let h = height.max(1);
        let wrapped = build_material_wgsl_compute_wrapper(eval_graph_wgsl)?;
        let module = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mat-wgsl-eval"),
            source: wgpu::ShaderSource::Wgsl(wrapped.into()),
        });
        let bgl0 = self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mat-wgsl-eval-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let mut tex_layout_entries = Vec::with_capacity(textures.len());
        let mut gpu_views = Vec::with_capacity(textures.len());
        for (idx, &(tw, th, px)) in textures.iter().enumerate() {
            let tw = tw.max(1);
            let th = th.max(1);
            tex_layout_entries.push(wgpu::BindGroupLayoutEntry {
                binding: idx as u32,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            });
            let tex = self.device.create_texture_with_data(
                &self.queue,
                &wgpu::TextureDescriptor {
                    label: Some("mat-wgsl-tex"),
                    size: wgpu::Extent3d { width: tw, height: th, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba32Float,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                },
                wgpu::util::TextureDataOrder::LayerMajor,
                bytemuck::cast_slice(px),
            );
            gpu_views.push(tex.create_view(&wgpu::TextureViewDescriptor::default()));
        }
        let bgl1 = (!tex_layout_entries.is_empty()).then(|| {
            self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("mat-wgsl-eval-bgl1"),
                entries: &tex_layout_entries,
            })
        });
        let mut layouts: Vec<&wgpu::BindGroupLayout> = vec![&bgl0];
        if let Some(ref b1) = bgl1 {
            layouts.push(b1);
        }
        let pl = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mat-wgsl-eval-pl"),
            bind_group_layouts: &layouts,
            push_constant_ranges: &[],
        });
        let pipeline = self.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("mat-wgsl-eval-cp"),
            layout: Some(&pl),
            module: &module,
            entry_point: Some("main_eval"),
            compilation_options: Default::default(),
            cache: None,
        });
        let dims = [w, h, 0u32, 0u32];
        let ubuf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mat-wgsl-dims"),
            contents: bytemuck::cast_slice(&dims),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let out_bytes = (w as u64) * (h as u64) * 4;
        let storage = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mat-wgsl-out"),
            size: out_bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mat-wgsl-readback"),
            size: out_bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let bg0 = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mat-wgsl-bg"),
            layout: &bgl0,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: ubuf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: storage.as_entire_binding() },
            ],
        });
        let bg1 = bgl1.as_ref().map(|b1| {
            let entries: Vec<wgpu::BindGroupEntry<'_>> = gpu_views
                .iter()
                .enumerate()
                .map(|(i, v)| wgpu::BindGroupEntry {
                    binding: i as u32,
                    resource: wgpu::BindingResource::TextureView(v),
                })
                .collect();
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("mat-wgsl-bg1"),
                layout: b1,
                entries: &entries,
            })
        });
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("mat-wgsl-enc"),
        });
        {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("mat-wgsl-pass"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&pipeline);
            cpass.set_bind_group(0, &bg0, &[]);
            if let Some(ref b1) = bg1 {
                cpass.set_bind_group(1, b1, &[]);
            }
            cpass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        }
        encoder.copy_buffer_to_buffer(&storage, 0, &readback, 0, out_bytes);
        self.queue.submit(std::iter::once(encoder.finish()));
        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        self.device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .map_err(|e| format!("WGSL material readback channel error: {e}"))?
            .map_err(|e| format!("WGSL material readback map failed: {e:?}"))?;
        let mapped = slice.get_mapped_range();
        let pixels = mapped.to_vec();
        drop(mapped);
        readback.unmap();
        Ok(pixels)
    }
}

fn build_material_wgsl_compute_wrapper(eval_graph_wgsl: &str) -> Result<String, String> {
    if !eval_graph_wgsl.contains("fn eval_graph(") || !eval_graph_wgsl.contains("struct GraphParams") {
        return Err("[CHECK] material WGSL missing GraphParams or fn eval_graph".to_string());
    }
    Ok(format!(
        "{eval_graph_wgsl}\n\
struct MatEvalDims {{ width: u32, height: u32, _p0: u32, _p1: u32, }}\n\
@group(0) @binding(0) var<uniform> mat_dims: MatEvalDims;\n\
@group(0) @binding(1) var<storage, read_write> mat_out: array<u32>;\n\
fn mat_lin_to_srgb(c: f32) -> f32 {{\n\
  let x = clamp(c, 0.0, 1.0);\n\
  if (x <= 0.0031308) {{ return x * 12.92; }}\n\
  return 1.055 * pow(x, 1.0 / 2.4) - 0.055;\n\
}}\n\
@compute @workgroup_size(8, 8, 1)\n\
fn main_eval(@builtin(global_invocation_id) gid: vec3<u32>) {{\n\
  if (gid.x >= mat_dims.width || gid.y >= mat_dims.height) {{ return; }}\n\
  let uv = vec2<f32>((f32(gid.x) + 0.5) / f32(mat_dims.width), (f32(gid.y) + 0.5) / f32(mat_dims.height));\n\
  var gp: GraphParams;\n\
  let g = eval_graph(gp, vec3<f32>(uv, 0.0), vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(0.0, 0.0, 1.0), uv, 1.0, 0.0, 1.0, 0.5, 1.0, 0.0, vec3<f32>(0.0), vec3<f32>(1.0));\n\
  let col = clamp(g.base_color + g.emissive, vec3<f32>(0.0), vec3<f32>(1.0));\n\
  let r = u32(round(mat_lin_to_srgb(col.x) * 255.0));\n\
  let gr = u32(round(mat_lin_to_srgb(col.y) * 255.0));\n\
  let b = u32(round(mat_lin_to_srgb(col.z) * 255.0));\n\
  let a = u32(round(clamp(g.opacity, 0.0, 1.0) * 255.0));\n\
  mat_out[gid.y * mat_dims.width + gid.x] = r | (gr << 8u) | (b << 16u) | (a << 24u);\n\
}}\n"
    ))
}

#[cfg(test)]
mod mat_wgsl_gpu_tests {
    #[test]
    fn mat02_wgsl_texture_binding_evaluates_on_gpu() {
        let Ok(renderer) = super::RigRenderer::new() else {
            return;
        };
        let wgsl = r#"
@group(1) @binding(0) var tex_0: texture_2d<f32>;
struct GraphParams { _dummy: f32, }
struct GraphOut {
  base_color: vec3<f32>, roughness: f32, metallic: f32, height: f32, ao: f32,
  emissive: vec3<f32>, opacity: f32, normal: vec3<f32>, ior: f32,
  subsurface_weight: f32, transmission_weight: f32, coat_weight: f32,
  coat_roughness: f32, sheen_weight: f32, specular_ior_level: f32,
  anisotropic: f32, thin_film_thickness: f32, thin_film_ior: f32,
}
fn eval_graph(params: GraphParams, position_obj: vec3<f32>, normal: vec3<f32>, tangent: vec3<f32>, bitangent: vec3<f32>, bent_normal: vec3<f32>, incoming: vec3<f32>, uv: vec2<f32>, ao: f32, curvature: f32, thickness: f32, axis_height: f32, boundary_dist: f32, mat_id: f32, bbox_min: vec3<f32>, bbox_size: vec3<f32>) -> GraphOut {
  let c = textureLoad(tex_0, vec2<i32>(0, 0), 0).rgb;
  return GraphOut(c, 0.5, 0.0, 0.5, 1.0, vec3<f32>(0.0), 1.0, normal, 1.5, 0.0, 0.0, 0.0, 0.03, 0.0, 0.5, 0.0, 0.0, 1.33);
}
"#;
        let tex_px = [[0.9f32, 0.1, 0.1, 1.0], [0.1, 0.9, 0.1, 1.0], [0.1, 0.1, 0.9, 1.0], [0.9, 0.9, 0.1, 1.0]];
        let out = renderer
            .evaluate_material_wgsl_with_textures_rgba(wgsl, &[(2, 2, &tex_px)], 2, 2)
            .expect("GPU texture WGSL eval");
        assert_eq!(out.len(), 16);
        assert!(out[0] > 200 && out[1] < 110 && out[2] < 110, "expected red-dominant GPU readback: {:?}", &out[0..4]);
    }
}
