//! Per-size G-buffer target allocation.
use super::pipeline::GbufferPipeline;
use super::prelude::*;
use super::types::*;

impl GbufferPipeline {
    pub(crate) fn ensure_targets(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        out_w: u32,
        out_h: u32,
        settings: &crate::schema::NprV3Settings,
        camera: &Camera3D,
    ) {
        let ssaa_scale = if out_w * 2 <= self.max_tex_dim && out_h * 2 <= self.max_tex_dim {
            2
        } else {
            1
        };
        if let Some(ref t) = self.targets {
            if t.out_w == out_w && t.out_h == out_h && t.ssaa_scale == ssaa_scale {
                let outline_u = Self::build_outline_uniform(
                    out_w * ssaa_scale,
                    out_h * ssaa_scale,
                    ssaa_scale,
                    settings,
                    camera,
                );
                queue.write_buffer(&t.outline_ubuf, 0, bytemuck::bytes_of(&outline_u));
                return;
            }
        }
        let ssaa_w = out_w * ssaa_scale;
        let ssaa_h = out_h * ssaa_scale;
        let ssaa_size = wgpu::Extent3d {
            width: ssaa_w,
            height: ssaa_h,
            depth_or_array_layers: 1,
        };
        let out_size = wgpu::Extent3d {
            width: out_w,
            height: out_h,
            depth_or_array_layers: 1,
        };

        let mk_ssaa = |label: &str, format: wgpu::TextureFormat, usage: wgpu::TextureUsages| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: ssaa_size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };

        let shaded_tex = mk_ssaa(
            "nprv3-shaded",
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let normal_tex = mk_ssaa(
            "nprv3-normal-z",
            wgpu::TextureFormat::Rgba16Float,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
        );
        let albedo_tex = mk_ssaa(
            "nprv3-albedo",
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
        );
        let object_id_tex = mk_ssaa(
            "nprv3-object-id",
            wgpu::TextureFormat::R32Uint,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
        );
        let depth_tex = mk_ssaa(
            "nprv3-depth",
            wgpu::TextureFormat::Depth32Float,
            // K-GP4: GP fragment manual scene-depth test samples this.
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let outlined_tex = mk_ssaa(
            "nprv3-outlined",
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let planar_refl_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nprv3-planar-refl"),
            size: out_size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let planar_refl_depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nprv3-planar-refl-depth"),
            size: out_size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let final_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nprv3-final"),
            size: out_size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });

        let shaded_view = shaded_tex.create_view(&Default::default());
        let normal_view = normal_tex.create_view(&Default::default());
        let albedo_view = albedo_tex.create_view(&Default::default());
        let object_id_view = object_id_tex.create_view(&Default::default());
        let depth_view = depth_tex.create_view(&Default::default());
        let outlined_view = outlined_tex.create_view(&Default::default());
        let history_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nprv3-history"),
            size: out_size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let history_view = history_tex.create_view(&Default::default());
        let planar_refl_view = planar_refl_tex.create_view(&Default::default());
        let planar_refl_depth_view = planar_refl_depth_tex.create_view(&Default::default());
        let final_view = final_tex.create_view(&Default::default());
        let final_copy_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nprv3-final-copy"),
            size: out_size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let final_copy_view = final_copy_tex.create_view(&Default::default());
        // K-GP7: GP accumulation + revealage targets. K-GP28: rendered
        // at 2x output resolution and perceptually downsampled.
        let gp_scale: u32 = if out_w * 2 <= self.max_tex_dim && out_h * 2 <= self.max_tex_dim {
            2
        } else {
            1
        };
        let gp_size = wgpu::Extent3d {
            width: out_w * gp_scale,
            height: out_h * gp_scale,
            depth_or_array_layers: 1,
        };
        let mk_gp_target = |label: &str| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: gp_size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let gp_tex = mk_gp_target("nprv3-gp-accum");
        let gp_view = gp_tex.create_view(&Default::default());
        let reveal_tex = mk_gp_target("nprv3-gp-reveal");
        let reveal_view = reveal_tex.create_view(&Default::default());
        // K-GP7 pre-GP scene snapshot at output size for per-layer holdout isolation.
        let gp_scene_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nprv3-gp-scene-copy"),
            size: out_size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let gp_scene_view = gp_scene_tex.create_view(&Default::default());
        // K-GP28 3-pass SMAA intermediate targets at GP supersample size.
        let gp_smaa_edge_tex = mk_gp_target("nprv3-gp-smaa-edge");
        let gp_smaa_edge_view = gp_smaa_edge_tex.create_view(&Default::default());
        let gp_smaa_weight_tex = mk_gp_target("nprv3-gp-smaa-weight");
        let gp_smaa_weight_view = gp_smaa_weight_tex.create_view(&Default::default());
        let gp_smaa_out_tex = mk_gp_target("nprv3-gp-smaa-out");
        let gp_smaa_out_view = gp_smaa_out_tex.create_view(&Default::default());
        // K-GP6 mask target + scratch target at the GP supersample size.
        let mask_tex = mk_gp_target("nprv3-gp-mask");
        let mask_view = mask_tex.create_view(&Default::default());
        let mask_tmp_tex = mk_gp_target("nprv3-gp-mask-tmp");
        let mask_tmp_view = mask_tmp_tex.create_view(&Default::default());
        // K-GP16 image-space shader FX ping-pong targets at GP supersample size.
        let gp_fx_ping_tex = mk_gp_target("nprv3-gp-fx-ping");
        let gp_fx_ping_view = gp_fx_ping_tex.create_view(&Default::default());
        let gp_fx_pong_tex = mk_gp_target("nprv3-gp-fx-pong");
        let gp_fx_pong_view = gp_fx_pong_tex.create_view(&Default::default());

        let outline_ubuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nprv3-outline-ubuf"),
            size: std::mem::size_of::<OutlineUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let outline_u = Self::build_outline_uniform(ssaa_w, ssaa_h, ssaa_scale, settings, camera);
        queue.write_buffer(&outline_ubuf, 0, bytemuck::bytes_of(&outline_u));
        let outline_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nprv3-outline-bg"),
            layout: &self.outline_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: outline_ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&shaded_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&normal_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&albedo_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&object_id_view),
                },
            ],
        });

        let resolve_ubuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("nprv3-resolve-ubuf"),
            contents: bytemuck::bytes_of(&ResolveUniform {
                dims: [ssaa_w as f32, ssaa_h as f32, ssaa_scale as f32, 0.0],
                post_params: [0.0; 4],
                post_extra: [0.0; 4],
                fx_meta: [0.0; 4],
                planar_plane: [0.0, 1.0, 0.0, 0.0],
                planar_opts: [0.0; 4],
                vol_ext: [0.0; 4],
                vol_albedo: [0.0; 4],
                vol_emission: [0.0; 4],
                vol_sun_dir: [0.0, 1.0, 0.0, 0.0],
                camera_pos: [0.0; 4],
                cam_forward: [0.0, 0.0, -1.0, 0.0],
                view_proj: Mat4::IDENTITY.to_cols_array_2d(),
                inv_view_proj: Mat4::IDENTITY.to_cols_array_2d(),
                prev_view_proj: Mat4::IDENTITY.to_cols_array_2d(),
                light_view_proj: Mat4::IDENTITY.to_cols_array_2d(),
                inv_view: Mat4::IDENTITY.to_cols_array_2d(),
                dof_extra: [0.0; 4],
                froxel_extra: [0.0; 4],
                sss_extra: [0.0; 4],
                ssgi_extra: [0.0; 4],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let unpadded = out_w * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bytes_per_row = ((unpadded + align - 1) / align) * align;
        let readback_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nprv3-readback-buf"),
            size: (padded_bytes_per_row as u64) * (out_h as u64),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        self.targets = Some(GbufferTargets {
            out_w,
            out_h,
            ssaa_scale,
            ssaa_h,
            shaded_view,
            normal_view,
            albedo_view,
            object_id_view,
            depth_view,
            outlined_view,
            planar_refl_view,
            planar_refl_depth_view,
            final_tex,
            final_view,
            final_copy_tex,
            final_copy_view,
            outline_bg,
            outline_ubuf,
            resolve_ubuf,
            readback_buf,
            padded_bytes_per_row,
            prev_view_proj: None,
            normal_tex,
            albedo_tex,
            object_id_tex,
            last_scene_rad: 16.0,
            history_tex,
            history_view,
            frame_index: 0,
            gp_tex,
            gp_view,
            reveal_tex,
            reveal_view,
            gp_scene_tex,
            gp_scene_view,
            gp_smaa_edge_tex,
            gp_smaa_edge_view,
            gp_smaa_weight_tex,
            gp_smaa_weight_view,
            gp_smaa_out_tex,
            gp_smaa_out_view,
            mask_tex,
            mask_view,
            mask_tmp_tex,
            mask_tmp_view,
            gp_fx_ping_tex,
            gp_fx_ping_view,
            gp_fx_pong_tex,
            gp_fx_pong_view,
            gp_scale,
        });
    }
}
