use super::*;

impl crate::pipeline::gbuffer_pass::GbufferPipeline {
    pub(crate) fn upload_gp_strokes(
        &mut self,
        device: &wgpu::Device,
        key: u64,
        segments: &[GpStrokeSegmentData],
    ) -> Result<(), String> {
        for s in segments {
            s.validate()?;
        }
        use wgpu::util::DeviceExt;
        let upload = |device: &wgpu::Device,
                          map: &mut std::collections::HashMap<u64, (wgpu::Buffer, u32)>,
                          part: Vec<GpStrokeSegmentData>| {
            if part.is_empty() {
                map.remove(&key);
                return;
            }
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("nprv3-gp-strokes"),
                contents: bytemuck::cast_slice(&part),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            });
            map.insert(key, (buffer, part.len() as u32));
        };
        let (normal, holdout): (Vec<_>, Vec<_>) = segments
            .iter()
            .copied()
            .partition(|s| (s.flags & GP_STROKE_HOLDOUT) == 0);
        upload(device, &mut self.gp_stroke_sets, normal);
        upload(device, &mut self.gp_holdout_sets, holdout);
        Ok(())
    }

    pub(crate) fn remove_gp_strokes(&mut self, key: u64) {
        self.gp_stroke_sets.remove(&key);
        self.gp_holdout_sets.remove(&key);
    }

    pub(crate) fn gp_stroke_count(&self, key: u64) -> u32 {
        self.gp_stroke_sets.get(&key).map(|(_, n)| *n).unwrap_or(0)
            + self.gp_holdout_sets.get(&key).map(|(_, n)| *n).unwrap_or(0)
    }

    pub(crate) fn set_gp_lights(&mut self, lights: &[GpLight]) {
        self.gp_lights = lights.to_vec();
    }

    pub(crate) fn upload_gp_fills(
        &mut self,
        device: &wgpu::Device,
        key: u64,
        verts: &[GpFillVertex],
    ) -> Result<(), String> {
        use wgpu::util::DeviceExt;
        let upload = |map: &mut std::collections::HashMap<u64, (wgpu::Buffer, u32)>,
                          part: Vec<GpFillVertex>| {
            if part.is_empty() {
                map.remove(&key);
                return;
            }
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("nprv3-gp-fills"),
                contents: bytemuck::cast_slice(&part),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            });
            map.insert(key, (buffer, part.len() as u32));
        };
        let (normal, holdout): (Vec<_>, Vec<_>) = verts.iter().copied().partition(|v| {
            (v.normal_flags[3] as u32 & GP_FILL_HOLDOUT) == 0
        });
        upload(&mut self.gp_fill_sets, normal);
        upload(&mut self.gp_fill_holdout_sets, holdout);
        Ok(())
    }

    pub(crate) fn remove_gp_fills(&mut self, key: u64) {
        self.gp_fill_sets.remove(&key);
        self.gp_fill_holdout_sets.remove(&key);
    }

    pub(crate) fn upload_gp_layer(
        &mut self,
        device: &wgpu::Device,
        key: u64,
        segments: &[GpStrokeSegmentData],
        fills: &[GpFillVertex],
        blend: GpBlendMode,
    ) -> Result<(), String> {
        self.upload_gp_strokes(device, key, segments)?;
        self.upload_gp_fills(device, key, fills)?;
        self.gp_layer_blends.insert(key, blend);
        Ok(())
    }

    pub(crate) fn remove_gp_layer(&mut self, key: u64) {
        self.remove_gp_strokes(key);
        self.remove_gp_fills(key);
        self.gp_layer_blends.remove(&key);
        self.gp_layer_masks.remove(&key);
        self.gp_layer_masks_multi.remove(&key);
        self.gp_layer_models.remove(&key);
        self.gp_layer_fx.remove(&key);
        self.gp_layer_stroke_textures.remove(&key);
        self.gp_layer_fill_textures.remove(&key);
    }

    pub(crate) fn upload_gp_layer_textures(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: u64,
        stroke_tex: Option<(&[u8], u32, u32)>,
        fill_tex: Option<(&[u8], u32, u32)>,
    ) {
        let upload_one = |tex_opt: Option<(&[u8], u32, u32)>, label: &str| {
            let (rgba, width, height) = tex_opt?;
            if width == 0 || height == 0 || rgba.len() < (width as usize * height as usize * 4) {
                return None;
            }
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &rgba[..width as usize * height as usize * 4],
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            Some((tex, view))
        };
        if let Some(t) = upload_one(stroke_tex, "nprv3-gp-stroke-tex") {
            self.gp_layer_stroke_textures.insert(key, t);
        } else {
            self.gp_layer_stroke_textures.remove(&key);
        }
        if let Some(t) = upload_one(fill_tex, "nprv3-gp-fill-tex") {
            self.gp_layer_fill_textures.insert(key, t);
        } else {
            self.gp_layer_fill_textures.remove(&key);
        }
    }

    pub(crate) fn upload_gp_mask_source(
        &mut self,
        device: &wgpu::Device,
        key: u64,
        segments: &[GpStrokeSegmentData],
        fills: &[GpFillVertex],
    ) -> Result<(), String> {
        use wgpu::util::DeviceExt;
        let mk = |label: &str, bytes: &[u8]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: bytes,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            })
        };
        if segments.is_empty() {
            self.gp_mask_stroke_sets.remove(&key);
        } else {
            let b = mk("nprv3-gp-mask-strokes", bytemuck::cast_slice(segments));
            self.gp_mask_stroke_sets
                .insert(key, (b, segments.len() as u32));
        }
        if fills.is_empty() {
            self.gp_mask_fill_sets.remove(&key);
        } else {
            let b = mk("nprv3-gp-mask-fills", bytemuck::cast_slice(fills));
            self.gp_mask_fill_sets
                .insert(key, (b, fills.len() as u32));
        }
        Ok(())
    }

    pub(crate) fn remove_gp_mask_source(&mut self, key: u64) {
        self.gp_mask_stroke_sets.remove(&key);
        self.gp_mask_fill_sets.remove(&key);
    }

    pub(crate) fn upload_gp_layer_masked(
        &mut self,
        device: &wgpu::Device,
        key: u64,
        segments: &[GpStrokeSegmentData],
        fills: &[GpFillVertex],
        blend: GpBlendMode,
        mask: Option<(u64, bool)>,
    ) -> Result<(), String> {
        self.upload_gp_layer(device, key, segments, fills, blend)?;
        match mask {
            Some(m) => {
                self.gp_layer_masks.insert(key, m);
                self.gp_layer_masks_multi.insert(key, vec![m]);
            }
            None => {
                self.gp_layer_masks.remove(&key);
                self.gp_layer_masks_multi.remove(&key);
            }
        }
        Ok(())
    }

    pub(crate) fn upload_gp_layer_multi_masked(
        &mut self,
        device: &wgpu::Device,
        key: u64,
        segments: &[GpStrokeSegmentData],
        fills: &[GpFillVertex],
        blend: GpBlendMode,
        masks: &[(u64, bool)],
    ) -> Result<(), String> {
        self.upload_gp_layer(device, key, segments, fills, blend)?;
        if masks.is_empty() {
            self.gp_layer_masks.remove(&key);
            self.gp_layer_masks_multi.remove(&key);
        } else {
            self.gp_layer_masks.insert(key, masks[0]);
            self.gp_layer_masks_multi.insert(key, masks.to_vec());
        }
        Ok(())
    }

    pub(crate) fn set_gp_layer_model(&mut self, key: u64, model: glam::Mat4) {
        self.gp_layer_models.insert(key, model);
    }

    pub(crate) fn remove_gp_layer_model(&mut self, key: u64) {
        self.gp_layer_models.remove(&key);
    }

    pub(crate) fn gp_fill_count(&self, key: u64) -> u32 {
        self.gp_fill_sets.get(&key).map(|(_, n)| *n).unwrap_or(0)
            + self.gp_fill_holdout_sets.get(&key).map(|(_, n)| *n).unwrap_or(0)
    }

    #[expect(clippy::too_many_arguments, reason = "explicit kernel/pipeline parameters match existing public/internal call contract without wrapper allocation")]
    pub(crate) fn draw_gp_strokes(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        targets: &crate::pipeline::gbuffer_pass::GbufferTargets,
        view_proj: glam::Mat4,
        winmat_11: f32,
        cam_right: glam::Vec3,
        cam_back: glam::Vec3,
        cam_pos: glam::Vec3,
        width: u32,
        height: u32,
    ) {
        if (self.gp_stroke_sets.is_empty()
            && self.gp_holdout_sets.is_empty()
            && self.gp_fill_sets.is_empty()
            && self.gp_fill_holdout_sets.is_empty())
            || width == 0
            || height == 0
        {
            return;
        }
        let gp_w = width * targets.gp_scale;
        let gp_h = height * targets.gp_scale;
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.gp_default_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &[255u8, 255, 255, 255],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let make_uniform = |model: glam::Mat4, holdout_mode: f32| GpStrokeUniform {
            view_proj: view_proj.to_cols_array_2d(),
            model: model.to_cols_array_2d(),
            viewport_res: [
                gp_w as f32,
                gp_h as f32,
                1.0 / gp_w as f32,
                1.0 / gp_h as f32,
            ],
            params: [winmat_11, 1.0, 0.0, holdout_mode],
            cam_right: [cam_right.x, cam_right.y, cam_right.z, 0.0],
            cam_back: [cam_back.x, cam_back.y, cam_back.z, 0.0],
        };
        let make_fill_uniform = |model: glam::Mat4, holdout_mode: f32| GpFillUniform {
            view_proj: view_proj.to_cols_array_2d(),
            model: model.to_cols_array_2d(),
            params: [holdout_mode, gp_w as f32, gp_h as f32, 0.0],
            camera_pos: [cam_pos.x, cam_pos.y, cam_pos.z, 1.0],
        };
        queue.write_buffer(
            &self.gp_light_buf,
            0,
            bytemuck::cast_slice(&gp_light_array(&self.gp_lights)),
        );
        let smaa_u = [
            gp_w as f32,
            gp_h as f32,
            1.0 / gp_w as f32,
            1.0 / gp_h as f32,
        ];
        queue.write_buffer(&self.gp_smaa_uniform_buf, 0, bytemuck::bytes_of(&smaa_u));

        let mut layer_keys: Vec<u64> = Vec::new();
        for k in self
            .gp_stroke_sets
            .keys()
            .chain(self.gp_holdout_sets.keys())
            .chain(self.gp_fill_sets.keys())
            .chain(self.gp_fill_holdout_sets.keys())
            .chain(self.gp_layer_blends.keys())
        {
            if !layer_keys.contains(k) {
                layer_keys.push(*k);
            }
        }
        layer_keys.sort_unstable();

        let mut key_slot_map: std::collections::HashMap<u64, usize> =
            std::collections::HashMap::new();
        let mut slot_models = [glam::Mat4::IDENTITY; 128];
        for (i, key) in layer_keys.iter().take(64).enumerate() {
            key_slot_map.insert(*key, i);
            slot_models[i] = self
                .gp_layer_models
                .get(key)
                .copied()
                .unwrap_or(glam::Mat4::IDENTITY);
        }
        let mut next_extra_slot = 64usize;
        for key in layer_keys.iter().take(64) {
            if let Some(masks) = self.gp_layer_masks_multi.get(key) {
                for &(mk, _) in masks {
                    if !key_slot_map.contains_key(&mk) && next_extra_slot < 127 {
                        if let Some(&m) = self.gp_layer_models.get(&mk) {
                            key_slot_map.insert(mk, next_extra_slot);
                            slot_models[next_extra_slot] = m;
                            next_extra_slot += 1;
                        }
                    }
                }
            }
        }
        {
            let stroke_slot_size = std::mem::size_of::<GpStrokeUniform>();
            let fill_slot_size = std::mem::size_of::<GpFillUniform>();
            let mut stroke_bytes = vec![0u8; 128 * 256];
            let mut holdout_bytes = vec![0u8; 128 * 256];
            let mut fill_bytes = vec![0u8; 128 * 256];
            let mut fill_holdout_bytes = vec![0u8; 128 * 256];
            for (s, &m) in slot_models.iter().enumerate() {
                let off = s * 256;
                stroke_bytes[off..off + stroke_slot_size]
                    .copy_from_slice(bytemuck::bytes_of(&make_uniform(m, 0.0)));
                holdout_bytes[off..off + stroke_slot_size]
                    .copy_from_slice(bytemuck::bytes_of(&make_uniform(m, 1.0)));
                fill_bytes[off..off + fill_slot_size]
                    .copy_from_slice(bytemuck::bytes_of(&make_fill_uniform(m, 0.0)));
                fill_holdout_bytes[off..off + fill_slot_size]
                    .copy_from_slice(bytemuck::bytes_of(&make_fill_uniform(m, 1.0)));
            }
            queue.write_buffer(&self.gp_stroke_uniform_buf, 0, &stroke_bytes);
            queue.write_buffer(&self.gp_holdout_uniform_buf, 0, &holdout_bytes);
            queue.write_buffer(&self.gp_fill_uniform_buf, 0, &fill_bytes);
            queue.write_buffer(&self.gp_fill_holdout_uniform_buf, 0, &fill_holdout_bytes);
        }

        {
            let mut slots = [[0.0f32; 4]; 64 * 16];
            for (i, key) in layer_keys.iter().take(64).enumerate() {
                let blend = self
                    .gp_layer_blends
                    .get(key)
                    .copied()
                    .unwrap_or_default();
                slots[i * 16] = [
                    width as f32,
                    height as f32,
                    targets.gp_scale as f32,
                    blend.code(),
                ];
            }
            queue.write_buffer(
                &self.gp_composite_uniform_buf,
                0,
                bytemuck::cast_slice(&slots),
            );
            let mut mslots = [[0.0f32; 4]; 64 * 16];
            for (i, key) in layer_keys.iter().take(64).enumerate() {
                if self
                    .gp_layer_masks_multi
                    .get(key)
                    .is_some_and(|m| !m.is_empty())
                {
                    mslots[i * 16] = [1.0, 0.0, 0.0, 0.0];
                }
            }
            queue.write_buffer(
                &self.gp_mask_uniform_buf,
                0,
                bytemuck::cast_slice(&mslots),
            );
        }

        let mut all_fx_passes: Vec<crate::pipeline::gp_fx::GpFxUniform> = Vec::new();
        let mut fx_layer_ranges: Vec<std::ops::Range<usize>> =
            Vec::with_capacity(layer_keys.len().min(64));
        for key in layer_keys.iter().take(64) {
            let start = all_fx_passes.len();
            if let Some(fx_list) = self.gp_layer_fx.get(key) {
                for fx in fx_list {
                    all_fx_passes.extend(fx.to_uniform_passes(gp_w, gp_h, targets.gp_scale));
                }
            }
            fx_layer_ranges.push(start..all_fx_passes.len());
        }
        let fx_uniform_size = std::mem::size_of::<crate::pipeline::gp_fx::GpFxUniform>();
        let fx_temp_buf: Option<wgpu::Buffer> = if !all_fx_passes.is_empty() {
            let mut fx_bytes = vec![0u8; all_fx_passes.len() * 256];
            for (idx, u) in all_fx_passes.iter().enumerate() {
                let off = idx * 256;
                fx_bytes[off..off + fx_uniform_size].copy_from_slice(bytemuck::bytes_of(u));
            }
            if all_fx_passes.len() <= 256 {
                queue.write_buffer(&self.gp_fx_uniform_buf, 0, &fx_bytes);
                None
            } else {
                use wgpu::util::DeviceExt;
                Some(device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("nprv3-gp-fx-uniform-overflow"),
                    contents: &fx_bytes,
                    usage: wgpu::BufferUsages::UNIFORM,
                }))
            }
        } else {
            None
        };
        let fx_uniform_buf = fx_temp_buf.as_ref().unwrap_or(&self.gp_fx_uniform_buf);

        let draw_sets = |encoder: &mut wgpu::CommandEncoder,
                         pipeline: &wgpu::RenderPipeline,
                         uniform_buf: &wgpu::Buffer,
                         sets: &std::collections::HashMap<u64, (wgpu::Buffer, u32)>,
                         key: u64,
                         slot: usize,
                         view: &wgpu::TextureView,
                         clear: bool,
                         label: &str| {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: if clear {
                            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                        } else {
                            wgpu::LoadOp::Load
                        },
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            rpass.set_pipeline(pipeline);
            if let Some((buffer, count)) = sets.get(&key) {
                if *count > 0 {
                    let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("nprv3-gp-stroke-bg"),
                        layout: &self.gp_stroke_bgl,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                    buffer: uniform_buf,
                                    offset: (slot * 256) as u64,
                                    size: std::num::NonZeroU64::new(
                                        std::mem::size_of::<GpStrokeUniform>() as u64,
                                    ),
                                }),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: buffer.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: wgpu::BindingResource::TextureView(&targets.depth_view),
                            },
                            wgpu::BindGroupEntry {
                                binding: 3,
                                resource: wgpu::BindingResource::Sampler(&self.gp_depth_sampler),
                            },
                            wgpu::BindGroupEntry {
                                binding: 4,
                                resource: self.gp_light_buf.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 5,
                                resource: wgpu::BindingResource::TextureView(
                                    self.gp_layer_stroke_textures
                                        .get(&key)
                                        .map(|(_, v)| v)
                                        .unwrap_or(&self.gp_default_tex_view),
                                ),
                            },
                            wgpu::BindGroupEntry {
                                binding: 6,
                                resource: wgpu::BindingResource::Sampler(&self.gp_tex_sampler),
                            },
                        ],
                    });
                    rpass.set_bind_group(0, &bg, &[]);
                    rpass.draw(0..6, 0..*count);
                }
            }
        };

        let draw_fill_sets = |encoder: &mut wgpu::CommandEncoder,
                              pipeline: &wgpu::RenderPipeline,
                              uniform_buf: &wgpu::Buffer,
                              sets: &std::collections::HashMap<u64, (wgpu::Buffer, u32)>,
                              key: u64,
                              slot: usize,
                              view: &wgpu::TextureView,
                              label: &str| {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            rpass.set_pipeline(pipeline);
            if let Some((buffer, count)) = sets.get(&key) {
                if *count > 0 {
                    let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("nprv3-gp-fill-bg"),
                        layout: &self.gp_fill_bgl,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                    buffer: uniform_buf,
                                    offset: (slot * 256) as u64,
                                    size: std::num::NonZeroU64::new(
                                        std::mem::size_of::<GpFillUniform>() as u64,
                                    ),
                                }),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: buffer.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: self.gp_light_buf.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 3,
                                resource: wgpu::BindingResource::TextureView(&targets.depth_view),
                            },
                            wgpu::BindGroupEntry {
                                binding: 4,
                                resource: wgpu::BindingResource::Sampler(&self.gp_depth_sampler),
                            },
                            wgpu::BindGroupEntry {
                                binding: 5,
                                resource: wgpu::BindingResource::TextureView(
                                    self.gp_layer_fill_textures
                                        .get(&key)
                                        .map(|(_, v)| v)
                                        .unwrap_or(&self.gp_default_tex_view),
                                ),
                            },
                            wgpu::BindGroupEntry {
                                binding: 6,
                                resource: wgpu::BindingResource::Sampler(&self.gp_tex_sampler),
                            },
                        ],
                    });
                    rpass.set_bind_group(0, &bg, &[]);
                    rpass.draw(0..*count, 0..1);
                }
            }
        };

        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &targets.final_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: &targets.gp_scene_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        for (layer_idx, key) in layer_keys.iter().take(64).enumerate() {
            draw_fill_sets(
                encoder,
                &self.gp_fill_holdout_pipeline,
                &self.gp_fill_holdout_uniform_buf,
                &self.gp_fill_holdout_sets,
                *key,
                layer_idx,
                &targets.reveal_view,
                "nprv3-gp-fill-reveal-pass",
            );
            draw_sets(
                encoder,
                &self.gp_holdout_pipeline,
                &self.gp_holdout_uniform_buf,
                &self.gp_holdout_sets,
                *key,
                layer_idx,
                &targets.reveal_view,
                false,
                "nprv3-gp-reveal-pass",
            );

            draw_fill_sets(
                encoder,
                &self.gp_fill_pipeline,
                &self.gp_fill_uniform_buf,
                &self.gp_fill_sets,
                *key,
                layer_idx,
                &targets.gp_view,
                "nprv3-gp-fill-pass",
            );
            draw_sets(
                encoder,
                &self.gp_stroke_pipeline,
                &self.gp_stroke_uniform_buf,
                &self.gp_stroke_sets,
                *key,
                layer_idx,
                &targets.gp_view,
                false,
                "nprv3-gp-accum-pass",
            );

            let has_normal = self.gp_fill_sets.get(key).is_some_and(|(_, c)| *c > 0)
                || self.gp_stroke_sets.get(key).is_some_and(|(_, c)| *c > 0);
            let gp_resolved_view = if has_normal {
                let edge_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("nprv3-gp-smaa-edge-bg"),
                    layout: &self.gp_smaa_edge_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&targets.gp_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&self.gp_smaa_sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: self.gp_smaa_uniform_buf.as_entire_binding(),
                        },
                    ],
                });
                {
                    let mut epass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("nprv3-gp-smaa-edge-pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &targets.gp_smaa_edge_view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        occlusion_query_set: None,
                        timestamp_writes: None,
                    });
                    epass.set_pipeline(&self.gp_smaa_edge_pipeline);
                    epass.set_bind_group(0, &edge_bg, &[]);
                    epass.draw(0..3, 0..1);
                }

                let weight_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("nprv3-gp-smaa-weight-bg"),
                    layout: &self.gp_smaa_weight_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&targets.gp_smaa_edge_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&self.gp_smaa_sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: self.gp_smaa_uniform_buf.as_entire_binding(),
                        },
                    ],
                });
                {
                    let mut wpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("nprv3-gp-smaa-weight-pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &targets.gp_smaa_weight_view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        occlusion_query_set: None,
                        timestamp_writes: None,
                    });
                    wpass.set_pipeline(&self.gp_smaa_weight_pipeline);
                    wpass.set_bind_group(0, &weight_bg, &[]);
                    wpass.draw(0..3, 0..1);
                }

                let blend_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("nprv3-gp-smaa-blend-bg"),
                    layout: &self.gp_smaa_blend_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&targets.gp_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(
                                &targets.gp_smaa_weight_view,
                            ),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::Sampler(&self.gp_smaa_sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: self.gp_smaa_uniform_buf.as_entire_binding(),
                        },
                    ],
                });
                {
                    let mut bpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("nprv3-gp-smaa-blend-pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &targets.gp_smaa_out_view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        occlusion_query_set: None,
                        timestamp_writes: None,
                    });
                    bpass.set_pipeline(&self.gp_smaa_blend_pipeline);
                    bpass.set_bind_group(0, &blend_bg, &[]);
                    bpass.draw(0..3, 0..1);
                }
                &targets.gp_smaa_out_view
            } else {
                &targets.gp_view
            };

            let fx_range = fx_layer_ranges[layer_idx].clone();
            let gp_resolved_view = if has_normal && !fx_range.is_empty() {
                let mut src_view = gp_resolved_view;
                for (pass_i, slot_idx) in fx_range.enumerate() {
                    let dst_view = if pass_i % 2 == 0 {
                        &targets.gp_fx_ping_view
                    } else {
                        &targets.gp_fx_pong_view
                    };
                    let fx_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("nprv3-gp-fx-bg"),
                        layout: &self.gp_fx_bgl,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::TextureView(src_view),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::Sampler(&self.gp_sampler),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                    buffer: fx_uniform_buf,
                                    offset: (slot_idx * 256) as u64,
                                    size: std::num::NonZeroU64::new(fx_uniform_size as u64),
                                }),
                            },
                        ],
                    });
                    let mut fpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("nprv3-gp-fx-pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: dst_view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        occlusion_query_set: None,
                        timestamp_writes: None,
                    });
                    fpass.set_pipeline(&self.gp_fx_pipeline);
                    fpass.set_bind_group(0, &fx_bg, &[]);
                    fpass.draw(0..3, 0..1);
                    src_view = dst_view;
                }
                src_view
            } else {
                gp_resolved_view
            };

            if let Some(masks) = self.gp_layer_masks_multi.get(key) {
                if !masks.is_empty() {
                    {
                        let _clear_mask = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("nprv3-gp-mask-clear-pass"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &targets.mask_view,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: wgpu::LoadOp::Clear(wgpu::Color {
                                        r: 0.0,
                                        g: 0.0,
                                        b: 0.0,
                                        a: 1.0,
                                    }),
                                    store: wgpu::StoreOp::Store,
                                },
                            })],
                            depth_stencil_attachment: None,
                            occlusion_query_set: None,
                            timestamp_writes: None,
                        });
                    }
                    for &(mask_key, invert) in masks {
                        let mask_slot = key_slot_map.get(&mask_key).copied().unwrap_or(127);
                        draw_fill_sets(
                            encoder,
                            &self.gp_fill_pipeline,
                            &self.gp_fill_uniform_buf,
                            &self.gp_mask_fill_sets,
                            mask_key,
                            mask_slot,
                            &targets.mask_tmp_view,
                            "nprv3-gp-mask-fill-pass",
                        );
                        draw_sets(
                            encoder,
                            &self.gp_stroke_pipeline,
                            &self.gp_stroke_uniform_buf,
                            &self.gp_mask_stroke_sets,
                            mask_key,
                            mask_slot,
                            &targets.mask_tmp_view,
                            false,
                            "nprv3-gp-mask-stroke-pass",
                        );
                        let combine_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                            label: Some("nprv3-gp-mask-combine-bg"),
                            layout: &self.gp_mask_combine_bgl,
                            entries: &[
                                wgpu::BindGroupEntry {
                                    binding: 0,
                                    resource: wgpu::BindingResource::TextureView(
                                        &targets.mask_tmp_view,
                                    ),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 1,
                                    resource: wgpu::BindingResource::Sampler(&self.gp_sampler),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 2,
                                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                        buffer: &self.gp_mask_combine_uniform_buf,
                                        offset: if invert { 256 } else { 0 },
                                        size: std::num::NonZeroU64::new(16),
                                    }),
                                },
                            ],
                        });
                        let mut cpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("nprv3-gp-mask-combine-pass"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &targets.mask_view,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: wgpu::LoadOp::Load,
                                    store: wgpu::StoreOp::Store,
                                },
                            })],
                            depth_stencil_attachment: None,
                            occlusion_query_set: None,
                            timestamp_writes: None,
                        });
                        cpass.set_pipeline(&self.gp_mask_combine_pipeline);
                        cpass.set_bind_group(0, &combine_bg, &[]);
                        cpass.draw(0..3, 0..1);
                    }
                }
            }

            encoder.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &targets.final_tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyTextureInfo {
                    texture: &targets.final_copy_tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
            let composite_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("nprv3-gp-composite-bg"),
                layout: &self.gp_composite_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(gp_resolved_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&targets.reveal_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.gp_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &self.gp_composite_uniform_buf,
                            offset: (layer_idx * 256) as u64,
                            size: std::num::NonZeroU64::new(16),
                        }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(&targets.final_copy_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::TextureView(&targets.mask_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 6,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &self.gp_mask_uniform_buf,
                            offset: (layer_idx * 256) as u64,
                            size: std::num::NonZeroU64::new(16),
                        }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 7,
                        resource: wgpu::BindingResource::TextureView(&targets.gp_scene_view),
                    },
                ],
            });
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nprv3-gp-composite-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.final_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            rpass.set_pipeline(&self.gp_composite_pipeline);
            rpass.set_bind_group(0, &composite_bg, &[]);
            rpass.draw(0..3, 0..1);
        }
    }
}


