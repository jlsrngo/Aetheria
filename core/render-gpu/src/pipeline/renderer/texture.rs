use super::*;

impl RigRenderer {
    pub fn has_texture(&self, key: u64) -> bool {
        self.textures.contains_key(&key)
    }

    pub fn texture_format(&self, key: u64) -> Option<wgpu::TextureFormat> {
        self.textures.get(&key).map(|t| t.format)
    }

    pub fn upload_rgba_texture(&mut self, key: u64, width: u32, height: u32, rgba: &[u8]) {
        self.upload_rgba_texture_with_space(key, width, height, rgba, TextureColorSpace::Srgb);
    }

    pub fn upload_rgba_texture_with_space(
        &mut self,
        key: u64,
        width: u32,
        height: u32,
        rgba: &[u8],
        color_space: TextureColorSpace,
    ) {
        let gpu_tex = Self::create_gpu_texture(
            &self.device,
            &self.queue,
            &self.tex_bgl,
            &self.sampler_legacy,
            &self.sampler_v2,
            &self.data_sampler,
            &self.default_normal_view,
            &self.default_orm_view,
            &self.default_emissive_view,
            &self.default_height_view,
            width,
            height,
            rgba,
            color_space,
        );
        self.textures.insert(key, gpu_tex);
        self.material_bgs.clear();
    }

    pub(crate) fn downsample_rgba_box(
        src: &[u8],
        sw: u32,
        sh: u32,
        color_space: TextureColorSpace,
    ) -> (u32, u32, Vec<u8>) {
        let dw = (sw / 2).max(1);
        let dh = (sh / 2).max(1);
        let mut dst = vec![0u8; (dw * dh * 4) as usize];
        let srgb_to_lin = |v: u8| -> f32 {
            let c = v as f32 / 255.0;
            if c <= 0.040_45 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let lin_to_srgb = |c: f32| -> u8 {
            let c = c.clamp(0.0, 1.0);
            let s = if c <= 0.003_130_8 {
                c * 12.92
            } else {
                1.055 * c.powf(1.0 / 2.4) - 0.055
            };
            (s.clamp(0.0, 1.0) * 255.0).round() as u8
        };
        for y in 0..dh {
            let sy0 = (y * 2).min(sh - 1);
            let sy1 = (sy0 + 1).min(sh - 1);
            for x in 0..dw {
                let sx0 = (x * 2).min(sw - 1);
                let sx1 = (sx0 + 1).min(sw - 1);
                let idx = [
                    ((sy0 * sw + sx0) * 4) as usize,
                    ((sy0 * sw + sx1) * 4) as usize,
                    ((sy1 * sw + sx0) * 4) as usize,
                    ((sy1 * sw + sx1) * 4) as usize,
                ];
                let di = ((y * dw + x) * 4) as usize;
                match color_space {
                    TextureColorSpace::Srgb => {
                        for c in 0..3 {
                            let avg =
                                idx.iter().map(|&i| srgb_to_lin(src[i + c])).sum::<f32>() * 0.25;
                            dst[di + c] = lin_to_srgb(avg);
                        }
                        let a_sum: u32 = idx.iter().map(|&i| src[i + 3] as u32).sum();
                        dst[di + 3] = ((a_sum + 2) / 4) as u8;
                    }
                    TextureColorSpace::Linear => {
                        for c in 0..4 {
                            let sum: u32 = idx.iter().map(|&i| src[i + c] as u32).sum();
                            dst[di + c] = ((sum + 2) / 4) as u8;
                        }
                    }
                    TextureColorSpace::Normal => {
                        let mut nx = 0.0f32;
                        let mut ny = 0.0f32;
                        let mut nz = 0.0f32;
                        for &i in &idx {
                            nx += src[i] as f32 / 255.0 * 2.0 - 1.0;
                            ny += src[i + 1] as f32 / 255.0 * 2.0 - 1.0;
                            nz += src[i + 2] as f32 / 255.0 * 2.0 - 1.0;
                        }
                        let len = (nx * nx + ny * ny + nz * nz).sqrt();
                        let (ux, uy, uz) = if len > 1e-4 {
                            (nx / len, ny / len, nz / len)
                        } else {
                            (0.0, 0.0, 1.0)
                        };
                        dst[di] = ((ux * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
                        dst[di + 1] = ((uy * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
                        dst[di + 2] = ((uz * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
                        let a_sum: u32 = idx.iter().map(|&i| src[i + 3] as u32).sum();
                        dst[di + 3] = ((a_sum + 2) / 4) as u8;
                    }
                }
            }
        }
        (dw, dh, dst)
    }

    pub(crate) fn create_texture_with_mips(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        rgba: &[u8],
        color_space: TextureColorSpace,
    ) -> (wgpu::Texture, wgpu::TextureView, wgpu::TextureFormat) {
        let w = width.max(1);
        let h = height.max(1);
        let mip_levels = (w.max(h) as f32).log2().floor() as u32 + 1;
        let size = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };
        let format = match color_space {
            TextureColorSpace::Srgb => wgpu::TextureFormat::Rgba8UnormSrgb,
            TextureColorSpace::Linear | TextureColorSpace::Normal => {
                wgpu::TextureFormat::Rgba8Unorm
            }
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rig-rgba-tex"),
            size,
            mip_level_count: mip_levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });

        let mut cur_w = w;
        let mut cur_h = h;
        let mut cur_data = rgba.to_vec();
        for level in 0..mip_levels {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: level,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &cur_data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * cur_w),
                    rows_per_image: Some(cur_h),
                },
                wgpu::Extent3d {
                    width: cur_w,
                    height: cur_h,
                    depth_or_array_layers: 1,
                },
            );
            if level + 1 < mip_levels {
                let (nw, nh, next_data) =
                    Self::downsample_rgba_box(&cur_data, cur_w, cur_h, color_space);
                cur_w = nw;
                cur_h = nh;
                cur_data = next_data;
            }
        }
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        (texture, view, format)
    }

    #[expect(clippy::too_many_arguments, reason = "explicit kernel/pipeline parameters match existing public/internal call contract without wrapper allocation")]
    pub(crate) fn create_material_bind_group(
        device: &wgpu::Device,
        tex_bgl: &wgpu::BindGroupLayout,
        albedo_view: &wgpu::TextureView,
        albedo_sampler: &wgpu::Sampler,
        normal_view: &wgpu::TextureView,
        orm_view: &wgpu::TextureView,
        emissive_view: &wgpu::TextureView,
        height_view: &wgpu::TextureView,
        data_sampler: &wgpu::Sampler,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rig-mat-bg"),
            layout: tex_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(albedo_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(albedo_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(normal_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(orm_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(emissive_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(data_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(height_view),
                },
            ],
        })
    }

    #[expect(clippy::too_many_arguments, reason = "explicit kernel/pipeline parameters match existing public/internal call contract without wrapper allocation")]
    pub(crate) fn create_gpu_texture(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        tex_bgl: &wgpu::BindGroupLayout,
        sampler_legacy: &wgpu::Sampler,
        sampler_v2: &wgpu::Sampler,
        data_sampler: &wgpu::Sampler,
        default_normal_view: &wgpu::TextureView,
        default_orm_view: &wgpu::TextureView,
        default_emissive_view: &wgpu::TextureView,
        default_height_view: &wgpu::TextureView,
        width: u32,
        height: u32,
        rgba: &[u8],
        color_space: TextureColorSpace,
    ) -> GpuTexture {
        let (texture, view, format) =
            Self::create_texture_with_mips(device, queue, width, height, rgba, color_space);
        let bind_group_legacy = Self::create_material_bind_group(
            device,
            tex_bgl,
            &view,
            sampler_legacy,
            default_normal_view,
            default_orm_view,
            default_emissive_view,
            default_height_view,
            data_sampler,
        );
        let bind_group_v2 = Self::create_material_bind_group(
            device,
            tex_bgl,
            &view,
            sampler_v2,
            default_normal_view,
            default_orm_view,
            default_emissive_view,
            default_height_view,
            data_sampler,
        );
        GpuTexture {
            _texture: texture,
            view,
            format,
            bind_group_legacy,
            bind_group_v2,
        }
    }
}
