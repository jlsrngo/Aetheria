//! The NprV3 G-buffer, outline, and medoid-resolve render passes.
use super::pipeline::GbufferPipeline;
use super::prelude::*;
use super::types::*;

impl GbufferPipeline {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_nprv3(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        shadow_depth_pipeline: &wgpu::RenderPipeline,
        shadow_depth_nocull_pipeline: &wgpu::RenderPipeline,
        shadow_frame_bgl: &wgpu::BindGroupLayout,
        shadow_frame_bg: &wgpu::BindGroup,
        shadow_map_view: &wgpu::TextureView,
        shadow_sampler: &wgpu::Sampler,
        default_tex_bg_v2: &wgpu::BindGroup,
        meshes: &HashMap<u64, GpuMesh>,
        item_bgs: &[&wgpu::BindGroup],
        width: u32,
        height: u32,
        clear_color: [f32; 4],
        light_dir: glam::Vec3,
        painterly_strength: f32,
        camera: &Camera3D,
        light_vp: Mat4,
        settings_opt: Option<&crate::schema::NprV3Settings>,
        items: &[DrawItem],
    ) -> Result<Vec<u8>, String> {
        let default_settings = crate::schema::NprV3Settings::default();
        let settings = settings_opt.unwrap_or(&default_settings);
        self.ensure_targets(device, queue, width, height, settings, camera);
        let mut frame_index = 0u32;
        if let Some(t) = self.targets.as_mut() {
            t.last_scene_rad = camera.eye.distance(camera.target).max(16.0);
            t.frame_index = t.frame_index.wrapping_add(1);
            frame_index = t.frame_index;
        }
        let t = self.targets.as_ref().ok_or("NprV3 targets missing")?;
        let outline_u = Self::build_outline_uniform(
            t.out_w * t.ssaa_scale,
            t.out_h * t.ssaa_scale,
            t.ssaa_scale,
            settings,
            camera,
        );
        queue.write_buffer(&t.outline_ubuf, 0, bytemuck::bytes_of(&outline_u));
        let aspect = width as f32 / height as f32;
        let view_mat = Mat4::look_at_rh(camera.eye, camera.target, camera.up);
        let inv_view_mat = view_mat.inverse();
        let cam_fwd = (camera.target - camera.eye).normalize_or_zero();
        let mut cur_vp = camera.view_proj(aspect);
        // K-REN17: Halton (2,3) sub-pixel jitter for temporal accumulation.
        if settings.taa_enabled {
            let (jx, jy) = halton_jitter(frame_index, t.out_w, t.out_h);
            cur_vp = Mat4::from_translation(glam::Vec3::new(jx, jy, 0.0)) * cur_vp;
        }
        let inv_vp = cur_vp.inverse();
        let tan_half_fov = (camera.fov_deg.to_radians() * 0.5).tan().max(0.05);
        let scene_rad = camera.eye.distance(camera.target).max(16.0);

        let pr_active = settings
            .planar_reflection
            .as_ref()
            .filter(|p| p.enabled && p.strength > 1e-4)
            .copied();
        let (pr_plane_n, pr_plane_d, pr_str, pr_tol) = if let Some(pr) = pr_active {
            let n = glam::Vec3::from_array(pr.plane_normal).normalize_or_zero();
            let o = glam::Vec3::from_array(pr.plane_origin);
            (
                n,
                -o.dot(n),
                pr.strength.clamp(0.0, 1.0),
                pr.plane_tolerance_m.max(0.01),
            )
        } else {
            (glam::Vec3::Y, 0.0, 0.0, 0.05)
        };
        let vol_active = settings
            .volumetric
            .as_ref()
            .filter(|v| v.enabled && v.density > 1e-5)
            .copied();
        let (vol_dens, vol_scat, vol_g, vol_falloff, vol_base, vol_max_d, vol_alb, vol_emit, froxel_extra) =
            if let Some(v) = vol_active {
                (
                    v.density.max(0.0),
                    v.scattering.max(0.0),
                    v.anisotropy.clamp(-0.9, 0.9),
                    v.height_falloff.max(0.0),
                    v.height_base,
                    v.max_distance.max(0.5),
                    v.albedo,
                    v.emission,
                    [
                        v.start_distance.max(0.0),
                        v.steps.clamp(1, 64) as f32,
                        if v.exponential_steps { 1.0 } else { 0.0 },
                        0.0,
                    ],
                )
            } else {
                (0.0, 0.0, 0.0, 0.0, 0.0, 24.0, [0.0; 3], [0.0; 3], [0.0; 4])
            };

        // K-REN18 physical DoF packing: aperture radius (m) from f-stop/focal,
        // focus distance (m), and focal length in output pixels.
        let dof_physical = settings.dof_fstop > 0.0 || settings.dof_focus_distance_m > 0.0;
        let dof_aperture_r_m = if settings.dof_fstop > 0.0 {
            (settings.dof_focal_mm.max(1.0) / 1000.0) / (2.0 * settings.dof_fstop)
        } else {
            0.0
        };
        let dof_focus_m = if settings.dof_focus_distance_m > 0.0 {
            settings.dof_focus_distance_m
        } else {
            settings.dof_focus_z.clamp(0.0, 1.0) * scene_rad
        };
        let dof_focal_px = (t.out_h as f32)
            / (2.0 * (camera.fov_deg * 0.5).to_radians().tan().max(1e-3));

        let resolve_u = ResolveUniform {
            dims: [
                (t.out_w * t.ssaa_scale) as f32,
                (t.out_h * t.ssaa_scale) as f32,
                t.ssaa_scale as f32,
                settings.dof_ratio,
            ],
            post_params: [
                settings.ssao_strength.clamp(0.0, 2.0),
                settings.bloom_strength.clamp(0.0, 2.0),
                settings.dof_strength.clamp(0.0, 2.0),
                if dof_physical {
                    dof_focus_m
                } else {
                    settings.dof_focus_z.clamp(0.0, 1.0)
                },
            ],
            post_extra: [
                if dof_physical {
                    dof_aperture_r_m
                } else {
                    settings.dof_aperture.max(0.001)
                },
                if settings.agx_tonemap { 1.0 } else { 0.0 },
                settings.ssgi_strength.clamp(0.0, 2.0),
                settings.motion_blur_strength.clamp(0.0, 2.0),
            ],
            fx_meta: [
                scene_rad,
                if t.prev_view_proj.is_some() { 1.0 } else { 0.0 },
                settings.ssr_strength.clamp(0.0, 2.0),
                pr_str,
            ],
            planar_plane: [pr_plane_n.x, pr_plane_n.y, pr_plane_n.z, pr_plane_d],
            planar_opts: [pr_tol, vol_dens, vol_scat, vol_g],
            vol_ext: [
                vol_falloff,
                vol_base,
                vol_max_d,
                if settings.taa_enabled { settings.taa_blend.clamp(0.0, 0.98) } else { 0.0 },
            ],
            vol_albedo: [vol_alb[0], vol_alb[1], vol_alb[2], 0.0],
            vol_emission: [vol_emit[0], vol_emit[1], vol_emit[2], 0.0],
            vol_sun_dir: [light_dir.x, light_dir.y, light_dir.z, 0.0],
            camera_pos: [camera.eye.x, camera.eye.y, camera.eye.z, 1.0],
            cam_forward: [cam_fwd.x, cam_fwd.y, cam_fwd.z, 0.0],
            view_proj: cur_vp.to_cols_array_2d(),
            inv_view_proj: inv_vp.to_cols_array_2d(),
            prev_view_proj: t.prev_view_proj.unwrap_or(cur_vp).to_cols_array_2d(),
            light_view_proj: light_vp.to_cols_array_2d(),
            inv_view: inv_view_mat.to_cols_array_2d(),
            dof_extra: [
                if dof_physical { 1.0 } else { 0.0 },
                dof_focal_px,
                settings.dof_blades as f32,
                settings.dof_rotation,
            ],
            froxel_extra,
            sss_extra: [
                settings.sss_strength.clamp(0.0, 2.0),
                settings.sss_radius.max(0.0),
                if settings.ssr_thickness_m > 0.0 {
                    settings.ssr_thickness_m / scene_rad.max(1e-3)
                } else {
                    0.0
                },
                settings.ssr_max_distance_m.max(0.0),
            ],
            ssgi_extra: [
                if settings.fast_gi_rings == 0 { 2.0 } else { settings.fast_gi_rings as f32 },
                0.0,
                0.0,
                0.0,
            ],
        };
        queue.write_buffer(&t.resolve_ubuf, 0, bytemuck::bytes_of(&resolve_u));
        let resolve_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nprv3-resolve-bg"),
            layout: &self.resolve_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: t.resolve_ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&t.outlined_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&t.normal_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&t.planar_refl_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(shadow_map_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(shadow_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(&t.history_view),
                },
            ],
        });

        let (csm_vps_mat, csm_splits) = if settings.csm_enabled {
            crate::csm_shadows::compute_csm_cascades(camera, aspect, light_dir, settings.csm_far_m)
        } else {
            ([Mat4::IDENTITY; 3], [0.0; 3])
        };

        let mut packed_lights = [GbLightUniform {
            pos_kind: [0.0; 4],
            dir_range: [0.0, -1.0, 0.0, 1.0],
            color_intensity: [0.0; 4],
            spot_params: [0.92, 0.78, -1.0, 0.0],
            area_params: [1.0, 1.0, 0.0, 0.0],
            area_up: [0.0, 1.0, 0.0, 0.0],
        }; 8];
        let mut extra_shadow_vps_mat =
            [Mat4::IDENTITY; crate::csm_shadows::MAX_EXTRA_SHADOW_LIGHTS];
        let mut active_extra_shadows = 0usize;
        let light_count = settings.extra_lights.len().min(8);
        for (dst, src) in packed_lights
            .iter_mut()
            .zip(settings.extra_lights.iter().take(8))
        {
            let kind_f = match src.kind {
                crate::schema::GpuLightKind::Point => 1.0,
                crate::schema::GpuLightKind::Spot => 2.0,
                crate::schema::GpuLightKind::AreaRect => 3.0,
                crate::schema::GpuLightKind::AreaDisk => 4.0,
            };
            dst.pos_kind = [src.position[0], src.position[1], src.position[2], kind_f];
            dst.dir_range = [
                src.direction[0],
                src.direction[1],
                src.direction[2],
                src.range.max(0.05),
            ];
            let kelvin = crate::pipeline::render_settings::kelvin_gains(src.temperature_kelvin);
            dst.color_intensity = [
                src.color[0].max(0.0) * kelvin[0],
                src.color[1].max(0.0) * kelvin[1],
                src.color[2].max(0.0) * kelvin[2],
                src.intensity.max(0.0),
            ];
            dst.area_params = [src.size[0].max(0.01), src.size[1].max(0.01), 0.0, 0.0];
            dst.area_up = [src.up[0], src.up[1], src.up[2], 0.0];
            let shadow_slot = if src.cast_shadow
                && active_extra_shadows < crate::csm_shadows::MAX_EXTRA_SHADOW_LIGHTS
            {
                let s = active_extra_shadows;
                extra_shadow_vps_mat[s] =
                    crate::csm_shadows::compute_extra_light_shadow_vp(src, camera.target);
                active_extra_shadows += 1;
                s as f32
            } else {
                -1.0
            };
            dst.spot_params = [src.spot_inner_cos, src.spot_outer_cos, shadow_slot, 0.0];
        }

        let (probe_enabled, probe_intensity, probe_sh) =
            if let Some(ref p) = settings.irradiance_probe {
                (
                    if p.enabled { 1.0 } else { 0.0 },
                    p.intensity.max(0.0),
                    p.sh_coeffs,
                )
            } else {
                (0.0, 0.0, [[0.0; 4]; 9])
            };
        // K-REN14 sphere-probe volume packing (max 4 probes, shader-blended).
        let sphere_count = settings.sphere_probes.len().min(4);
        let (probe_enabled, probe_intensity) = if sphere_count > 0 {
            (1.0, 1.0)
        } else {
            (probe_enabled, probe_intensity)
        };
        let mut probe_points = [[0.0f32; 4]; 4];
        let mut probe_coeffs = [[0.0f32; 4]; 36];
        for (i, p) in settings.sphere_probes.iter().take(4).enumerate() {
            probe_points[i] = [p.center[0], p.center[1], p.center[2], p.intensity.max(0.0)];
            probe_coeffs[i * 9..i * 9 + 9].copy_from_slice(&p.sh_coeffs);
            // Radius rides in the unused .w of the first SH coefficient.
            probe_coeffs[i * 9][3] = p.radius.max(0.0);
        }
        let probe_vol_meta = [sphere_count as f32, 0.0, 0.0, 0.0];

        let gb_frame_u = GbFrameUniform {
            view_proj: cur_vp.to_cols_array_2d(),
            view: view_mat.to_cols_array_2d(),
            camera_pos: [camera.eye.x, camera.eye.y, camera.eye.z, 2.0],
            light_dir: [light_dir.x, light_dir.y, light_dir.z, painterly_strength],
            fog_color: clear_color,
            light_view_proj: light_vp.to_cols_array_2d(),
            scene_params: [
                scene_rad,
                tan_half_fov,
                t.ssaa_h as f32,
                settings_opt.map(|s| s.shade_steps as f32).unwrap_or(0.50),
            ],
            light_meta: [
                light_count as f32,
                settings.pcss_softness.clamp(0.0, 4.0),
                settings.direct_light_clamp.max(0.0),
                0.0,
            ],
            ibl_params: [
                settings.ibl_sky_tint[0].max(0.0),
                settings.ibl_sky_tint[1].max(0.0),
                settings.ibl_sky_tint[2].max(0.0),
                settings.ibl_intensity.max(0.0),
            ],
            csm_meta: [
                if settings.csm_enabled { 1.0 } else { 0.0 },
                csm_splits[0],
                csm_splits[1],
                csm_splits[2],
            ],
            clip_plane: [pr_plane_n.x, pr_plane_n.y, pr_plane_n.z, pr_plane_d],
            probe_meta: [probe_enabled, probe_intensity, 0.0, 0.005],
            probe_sh,
            extra_lights: packed_lights,
            csm_view_projs: [
                csm_vps_mat[0].to_cols_array_2d(),
                csm_vps_mat[1].to_cols_array_2d(),
                csm_vps_mat[2].to_cols_array_2d(),
            ],
            extra_light_shadow_vps: [
                extra_shadow_vps_mat[0].to_cols_array_2d(),
                extra_shadow_vps_mat[1].to_cols_array_2d(),
                extra_shadow_vps_mat[2].to_cols_array_2d(),
                extra_shadow_vps_mat[3].to_cols_array_2d(),
                extra_shadow_vps_mat[4].to_cols_array_2d(),
            ],
            probe_vol_meta,
            probe_points,
            probe_coeffs,
        };
        let frame_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("nprv3-frame-ubuf"),
            contents: bytemuck::bytes_of(&gb_frame_u),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let frame_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nprv3-frame-bg"),
            layout: &self.gb_frame_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(shadow_map_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(shadow_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&self.shadow_array_view),
                },
            ],
        });

        let align = device.limits().min_uniform_buffer_offset_alignment.max(256) as usize;
        let obj_size = std::mem::size_of::<GbObjectUniform>();
        let stride = ((obj_size + align - 1) / align) * align;
        let mut obj_bytes = vec![0u8; items.len().max(1) * stride];
        for (i, item) in items.iter().enumerate() {
            let use_tex = if matches!(item.kind, DrawKind::CutoutPart(_) | DrawKind::Backdrop25d)
                && item.texture_key.is_some()
            {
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
            let oid = match item.kind {
                DrawKind::Backdrop25d | DrawKind::ContactShadow => 0u32,
                DrawKind::ToonNoOutline => 0u32,
                _ => {
                    if item.object_id != 0 {
                        item.object_id
                    } else {
                        (i as u32) + 2
                    }
                }
            };
            let u = GbObjectUniform {
                model: item.model.to_cols_array_2d(),
                base_color: item.base_color,
                shadow_color: item.shadow_color,
                outline_color: item.outline_color,
                params: [
                    item.outline_width,
                    settings.rim_strength.unwrap_or(item.rim_strength),
                    use_tex,
                    item.fog_strength,
                ],
                rim_color: item.rim_color,
                mtoon_params: item.mtoon_params,
                uv_transform: item.uv_transform,
                material_flags: [
                    if item.normal_texture_key.is_some() {
                        1.0
                    } else {
                        0.0
                    },
                    item.normal_scale,
                    item.ao_strength,
                    if item.orm_texture_key.is_some() {
                        1.0
                    } else {
                        0.0
                    },
                ],
                emissive_factor: [
                    item.emissive_factor[0],
                    item.emissive_factor[1],
                    item.emissive_factor[2],
                    if item.emissive_texture_key.is_some() {
                        1.0
                    } else {
                        0.0
                    },
                ],
                extra_material: [
                    if item.height_texture_key.is_some() {
                        1.0
                    } else {
                        0.0
                    },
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
                id_info: [oid, 0, 0, 0],
            };
            let s = i * stride;
            obj_bytes[s..s + obj_size].copy_from_slice(bytemuck::bytes_of(&u));
        }
        let obj_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("nprv3-obj-ubuf"),
            contents: &obj_bytes,
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let obj_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nprv3-obj-bg"),
            layout: &self.gb_object_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &obj_buf,
                    offset: 0,
                    size: std::num::NonZeroU64::new(obj_size as u64),
                }),
            }],
        });

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("nprv3-encoder"),
        });

        // Pass 0: 2048 Shadow Depth
        {
            let mut spass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nprv3-shadow-pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: shadow_map_view,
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
                    shadow_depth_nocull_pipeline
                } else {
                    shadow_depth_pipeline
                });
                spass.set_bind_group(0, shadow_frame_bg, &[]);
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
                    if let Some(gm) = meshes.get(&item.mesh_key) {
                        spass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                        spass.set_bind_group(
                            2,
                            item_bgs.get(i).copied().unwrap_or(default_tex_bg_v2),
                            &[],
                        );
                        spass.set_vertex_buffer(0, gm.vbuf.slice(..));
                        spass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                        spass.draw_indexed(0..gm.index_count, 0, 0..1);
                    }
                }
            }
        }

        // Pass 0b: Optional 3-CSM Cascades (layers 0..2) + Spot/Point Shadow Slots (layers 3..7)
        let mut extra_layer_jobs: Vec<(usize, Mat4)> = Vec::new();
        if settings.csm_enabled {
            for c in 0..crate::csm_shadows::CSM_CASCADE_COUNT {
                extra_layer_jobs.push((c, csm_vps_mat[c]));
            }
        }
        for s in 0..active_extra_shadows {
            extra_layer_jobs.push((
                crate::csm_shadows::CSM_CASCADE_COUNT + s,
                extra_shadow_vps_mat[s],
            ));
        }
        for (layer_idx, layer_vp) in extra_layer_jobs {
            let layer_fu = crate::renderer::FrameUniform {
                view_proj: cur_vp.to_cols_array_2d(),
                camera_pos: [camera.eye.x, camera.eye.y, camera.eye.z, 2.0],
                light_dir: [light_dir.x, light_dir.y, light_dir.z, painterly_strength],
                fog_color: clear_color,
                light_view_proj: layer_vp.to_cols_array_2d(),
            };
            let layer_ubuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("nprv3-shadow-layer-ubuf"),
                contents: bytemuck::bytes_of(&layer_fu),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let layer_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("nprv3-shadow-layer-bg"),
                layout: shadow_frame_bgl,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: layer_ubuf.as_entire_binding(),
                }],
            });
            let mut lpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nprv3-shadow-array-pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_array_layers[layer_idx],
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
                lpass.set_pipeline(if ds {
                    shadow_depth_nocull_pipeline
                } else {
                    shadow_depth_pipeline
                });
                lpass.set_bind_group(0, &layer_bg, &[]);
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
                    if let Some(gm) = meshes.get(&item.mesh_key) {
                        lpass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                        lpass.set_bind_group(
                            2,
                            item_bgs.get(i).copied().unwrap_or(default_tex_bg_v2),
                            &[],
                        );
                        lpass.set_vertex_buffer(0, gm.vbuf.slice(..));
                        lpass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                        lpass.draw_indexed(0..gm.index_count, 0, 0..1);
                    }
                }
            }
        }

        // Pass 0c: Optional Planar Mirror Reflection Pass (M34)
        if let Some(pr) = pr_active {
            let p0 = glam::Vec3::from_array(pr.plane_origin);
            let pn = glam::Vec3::from_array(pr.plane_normal).normalize_or_zero();
            let refl_m = crate::light_probes::compute_reflection_matrix(p0, pn);
            let refl_vp = cur_vp * refl_m;
            let refl_v = view_mat * refl_m;
            let refl_eye = refl_m.transform_point3(camera.eye);
            let refl_frame_u = GbFrameUniform {
                view_proj: refl_vp.to_cols_array_2d(),
                view: refl_v.to_cols_array_2d(),
                camera_pos: [refl_eye.x, refl_eye.y, refl_eye.z, 2.0],
                probe_meta: [
                    probe_enabled,
                    probe_intensity,
                    1.0,
                    pr.clip_bias_m.max(0.001),
                ],
                ..gb_frame_u
            };
            let refl_frame_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("nprv3-planar-refl-frame-ubuf"),
                contents: bytemuck::bytes_of(&refl_frame_u),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let refl_frame_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("nprv3-planar-refl-frame-bg"),
                layout: &self.gb_frame_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: refl_frame_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(shadow_map_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(shadow_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&self.shadow_array_view),
                    },
                ],
            });
            let mut pr_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nprv3-planar-reflection-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.planar_refl_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.planar_refl_depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            pr_pass.set_pipeline(&self.planar_refl_pipeline);
            pr_pass.set_bind_group(0, &refl_frame_bg, &[]);
            for (i, item) in items.iter().enumerate() {
                if item.alpha_blend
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
                if let Some(gm) = meshes.get(&item.mesh_key) {
                    pr_pass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                    pr_pass.set_bind_group(
                        2,
                        item_bgs.get(i).copied().unwrap_or(default_tex_bg_v2),
                        &[],
                    );
                    pr_pass.set_vertex_buffer(0, gm.vbuf.slice(..));
                    pr_pass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    pr_pass.draw_indexed(0..gm.index_count, 0, 0..1);
                }
            }
        }

        // Pass 1: 4-Attachment G-Buffer MRT at SSAA resolution
        {
            let mut gpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nprv3-gbuffer-pass"),
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: &t.shaded_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: clear_color[0] as f64,
                                g: clear_color[1] as f64,
                                b: clear_color[2] as f64,
                                a: clear_color[3] as f64,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &t.normal_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: 0.0,
                                g: 0.0,
                                b: 1.0,
                                a: 1.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &t.albedo_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &t.object_id_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });

            // 2.5D backdrops first (alpha-blended nocull for NprV3 parity, F-15)
            gpass.set_pipeline(&self.alpha_mtoon_nocull_pipeline);
            gpass.set_bind_group(0, &frame_bg, &[]);
            for (i, item) in items.iter().enumerate() {
                if item.kind != DrawKind::Backdrop25d {
                    continue;
                }
                if let Some(gm) = meshes.get(&item.mesh_key) {
                    gpass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                    gpass.set_bind_group(
                        2,
                        item_bgs.get(i).copied().unwrap_or(default_tex_bg_v2),
                        &[],
                    );
                    gpass.set_vertex_buffer(0, gm.vbuf.slice(..));
                    gpass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    gpass.draw_indexed(0..gm.index_count, 0, 0..1);
                }
            }

            // Opaque Toon & MToon solids
            for ds in [false, true] {
                gpass.set_pipeline(if ds {
                    &self.nocull_pipeline
                } else {
                    &self.solid_pipeline
                });
                gpass.set_bind_group(0, &frame_bg, &[]);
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
                    if let Some(gm) = meshes.get(&item.mesh_key) {
                        gpass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                        gpass.set_bind_group(
                            2,
                            item_bgs.get(i).copied().unwrap_or(default_tex_bg_v2),
                            &[],
                        );
                        gpass.set_vertex_buffer(0, gm.vbuf.slice(..));
                        gpass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                        gpass.draw_indexed(0..gm.index_count, 0, 0..1);
                    }
                }
            }

            // Double-sided CutoutPart layers (alpha-blended, sorted back-to-front by z_order & camera distance, F-15)
            let mut cutout_indices: Vec<(usize, i32, f32)> = items
                .iter()
                .enumerate()
                .filter_map(|(i, item)| {
                    if let DrawKind::CutoutPart(z_order) = item.kind {
                        let gm = meshes.get(&item.mesh_key)?;
                        let world_center = (item.model * gm.center.extend(1.0)).truncate();
                        let dist2 = world_center.distance_squared(camera.eye);
                        Some((i, z_order, dist2))
                    } else {
                        None
                    }
                })
                .collect();
            if !cutout_indices.is_empty() {
                cutout_indices.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| b.2.total_cmp(&a.2)));
                gpass.set_pipeline(&self.alpha_mtoon_nocull_pipeline);
                gpass.set_bind_group(0, &frame_bg, &[]);
                for (i, _, _) in cutout_indices {
                    let item = &items[i];
                    if let Some(gm) = meshes.get(&item.mesh_key) {
                        gpass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                        gpass.set_bind_group(
                            2,
                            item_bgs.get(i).copied().unwrap_or(default_tex_bg_v2),
                            &[],
                        );
                        gpass.set_vertex_buffer(0, gm.vbuf.slice(..));
                        gpass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                        gpass.draw_indexed(0..gm.index_count, 0, 0..1);
                    }
                }
            }

            // Alpha-blended FacePatch layers
            gpass.set_pipeline(&self.alpha_pipeline);
            gpass.set_bind_group(0, &frame_bg, &[]);
            for (i, item) in items.iter().enumerate() {
                if item.kind != DrawKind::FacePatch {
                    continue;
                }
                if let Some(gm) = meshes.get(&item.mesh_key) {
                    gpass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                    gpass.set_bind_group(
                        2,
                        item_bgs.get(i).copied().unwrap_or(default_tex_bg_v2),
                        &[],
                    );
                    gpass.set_vertex_buffer(0, gm.vbuf.slice(..));
                    gpass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    gpass.draw_indexed(0..gm.index_count, 0, 0..1);
                }
            }

            // Alpha-blended Toon / MToon layers sorted back-to-front (F-14)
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
                    let gm = meshes.get(&item.mesh_key)?;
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
                    gpass.set_pipeline(if item.double_sided {
                        &self.alpha_mtoon_nocull_pipeline
                    } else {
                        &self.alpha_mtoon_cull_pipeline
                    });
                    gpass.set_bind_group(0, &frame_bg, &[]);
                    active_ds = Some(item.double_sided);
                }
                if let Some(gm) = meshes.get(&item.mesh_key) {
                    gpass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                    gpass.set_bind_group(
                        2,
                        item_bgs.get(i).copied().unwrap_or(default_tex_bg_v2),
                        &[],
                    );
                    gpass.set_vertex_buffer(0, gm.vbuf.slice(..));
                    gpass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    gpass.draw_indexed(0..gm.index_count, 0, 0..1);
                }
            }
        }

        // Blended floor shadows are composited before outline and resolve.
        {
            let mut shadow_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nprv3-contact-shadow-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.shaded_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            shadow_pass.set_pipeline(&self.contact_shadow_pipeline);
            shadow_pass.set_bind_group(0, &frame_bg, &[]);
            for (i, item) in items.iter().enumerate() {
                if item.kind != DrawKind::ContactShadow {
                    continue;
                }
                if let Some(gm) = meshes.get(&item.mesh_key) {
                    shadow_pass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                    shadow_pass.set_bind_group(
                        2,
                        item_bgs.get(i).copied().unwrap_or(default_tex_bg_v2),
                        &[],
                    );
                    shadow_pass.set_vertex_buffer(0, gm.vbuf.slice(..));
                    shadow_pass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    shadow_pass.draw_indexed(0..gm.index_count, 0, 0..1);
                }
            }
        }

        // Pass 2: Fullscreen 5-Tier G-Buffer Outline Cascade at SSAA resolution
        {
            let mut opass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nprv3-outline-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.outlined_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            opass.set_pipeline(&self.outline_pipeline);
            opass.set_bind_group(0, &t.outline_bg, &[]);
            opass.draw(0..3, 0..1);
        }

        // Pass 3: Perceptual OKLab Medoid SSAA Resolve (ssaa_w x ssaa_h -> width x height)
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nprv3-medoid-resolve-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.final_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            rpass.set_pipeline(&self.resolve_pipeline);
            rpass.set_bind_group(0, &resolve_bg, &[]);
            rpass.draw(0..3, 0..1);
        }

        // K-SIM21: 3D simulation volume raymarching over the resolved frame.
        if !self.sim_volumes.is_empty() {
            self.draw_sim_volumes(
                device,
                &mut encoder,
                queue,
                t,
                inv_vp,
                camera.eye,
                cam_fwd,
                light_dir,
                width,
                height,
            );
        }

        // K-REN19: Gaussian splats composite over the resolved frame.
        if !self.splat_sets.is_empty() {
            self.draw_splats(
                device,
                &mut encoder,
                queue,
                t,
                cur_vp,
                glam::Vec3::new(inv_view_mat.x_axis.x, inv_view_mat.x_axis.y, inv_view_mat.x_axis.z),
                glam::Vec3::new(inv_view_mat.y_axis.x, inv_view_mat.y_axis.y, inv_view_mat.y_axis.z),
            );
        }

        // K-REN19: hair-curve segments over the resolved frame.
        if !self.curve_sets.is_empty() {
            self.draw_curves(
                device,
                &mut encoder,
                queue,
                t,
                cur_vp,
                glam::Vec3::new(inv_view_mat.x_axis.x, inv_view_mat.x_axis.y, inv_view_mat.x_axis.z),
                glam::Vec3::new(inv_view_mat.y_axis.x, inv_view_mat.y_axis.y, inv_view_mat.y_axis.z),
            );
        }

        // K-GP1/K-GP7: Grease Pencil strokes over the resolved frame.
        if !self.gp_stroke_sets.is_empty()
            || !self.gp_holdout_sets.is_empty()
            || !self.gp_fill_sets.is_empty()
            || !self.gp_fill_holdout_sets.is_empty()
        {
            self.draw_gp_strokes(
                device,
                &mut encoder,
                queue,
                t,
                cur_vp,
                camera.proj_11(aspect),
                glam::Vec3::new(inv_view_mat.x_axis.x, inv_view_mat.x_axis.y, inv_view_mat.x_axis.z),
                glam::Vec3::new(inv_view_mat.z_axis.x, inv_view_mat.z_axis.y, inv_view_mat.z_axis.z),
                camera.eye,
                width,
                height,
            );
        }

        // K-REN17: snapshot this frame into the TAA history for the next frame.
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &t.final_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: &t.history_tex,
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

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &t.final_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &t.readback_buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(t.padded_bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        queue.submit(std::iter::once(encoder.finish()));

        let slice = t.readback_buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .map_err(|e| format!("NprV3 readback channel error: {}", e))?
            .map_err(|e| format!("NprV3 readback map failed: {:?}", e))?;

        let mapped = slice.get_mapped_range();
        let row_bytes = (width * 4) as usize;
        let padded = t.padded_bytes_per_row as usize;
        let mut rgba = vec![0u8; row_bytes * height as usize];
        for y in 0..height as usize {
            rgba[y * row_bytes..(y + 1) * row_bytes]
                .copy_from_slice(&mapped[y * padded..y * padded + row_bytes]);
        }
        drop(mapped);
        t.readback_buf.unmap();
        if let Some(ref mut tgt) = self.targets {
            tgt.prev_view_proj = Some(cur_vp);
        }
        Ok(rgba)
    }

    /// K-REN20: reads back the last frame's G-buffer passes (normal-Z, albedo,
    /// object-id) at output resolution (2×2 SSAA downsample).
    pub(crate) fn readback_passes(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<GpuPassBuffers, String> {
        let (normal_tex, albedo_tex, object_id_tex, out_w, out_h, ssaa, scene_rad) = {
            let t = self.targets.as_ref().ok_or("[CHECK] no G-buffer targets; render a frame first")?;
            (
                t.normal_tex.clone(),
                t.albedo_tex.clone(),
                t.object_id_tex.clone(),
                t.out_w,
                t.out_h,
                t.ssaa_scale.max(1),
                t.last_scene_rad,
            )
        };
        let (sw, sh) = (out_w * ssaa, out_h * ssaa);
        let normal_bytes = readback_texture(device, queue, &normal_tex, sw, sh, 8);
        let albedo_bytes = readback_texture(device, queue, &albedo_tex, sw, sh, 4);
        let oid_bytes = readback_texture(device, queue, &object_id_tex, sw, sh, 4);

        let n_out = (out_w * out_h) as usize;
        let mut normal = vec![[0.0f32; 3]; n_out];
        let mut normalized_z = vec![0.0f32; n_out];
        let mut albedo = vec![[0u8; 4]; n_out];
        let mut object_id = vec![0u32; n_out];
        let s = ssaa as usize;
        fn decode_px<'a>(bytes: &'a [u8], sw: usize, x: usize, y: usize, bpp: usize) -> &'a [u8] {
            let i = (y * sw + x) * bpp;
            &bytes[i..i + bpp]
        }
        for y in 0..out_h as usize {
            for x in 0..out_w as usize {
                let di = y * out_w as usize + x;
                // Normal + normalized-Z: average the SSAA block (f16 decode).
                let (mut nx, mut ny, mut nz, mut zw) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
                let mut alb = [0u32; 4];
                let mut cnt = 0.0f64;
                for oy in 0..s {
                    for ox in 0..s {
                        let sx = x * s + ox;
                        let sy = y * s + oy;
                        let nb = decode_px(&normal_bytes, sw as usize, sx, sy, 8);
                        nx += f16_to_f32_bits(u16::from_le_bytes(nb[0..2].try_into().unwrap())) as f64;
                        ny += f16_to_f32_bits(u16::from_le_bytes(nb[2..4].try_into().unwrap())) as f64;
                        nz += f16_to_f32_bits(u16::from_le_bytes(nb[4..6].try_into().unwrap())) as f64;
                        zw += f16_to_f32_bits(u16::from_le_bytes(nb[6..8].try_into().unwrap())) as f64;
                        let ab = decode_px(&albedo_bytes, sw as usize, sx, sy, 4);
                        for c in 0..4 {
                            alb[c] += ab[c] as u32;
                        }
                        cnt += 1.0;
                    }
                }
                let inv = 1.0 / cnt.max(1.0);
                normal[di] = [(nx * inv) as f32, (ny * inv) as f32, (nz * inv) as f32];
                normalized_z[di] = (zw * inv) as f32;
                albedo[di] = [
                    (alb[0] as f64 * inv).round() as u8,
                    (alb[1] as f64 * inv).round() as u8,
                    (alb[2] as f64 * inv).round() as u8,
                    (alb[3] as f64 * inv).round() as u8,
                ];
                // Object id: centre sample of the SSAA block.
                let cb = decode_px(&oid_bytes, sw as usize, x * s + s / 2, y * s + s / 2, 4);
                object_id[di] = u32::from_le_bytes(cb.try_into().unwrap());
            }
        }
        Ok(GpuPassBuffers {
            width: out_w,
            height: out_h,
            normal,
            albedo,
            object_id,
            normalized_z,
            scene_rad,
        })
    }
}

/// Copies a whole texture into a freshly allocated staging buffer and returns
/// tightly-packed rows. `bytes_per_texel` is the texel size (4 or 8 here).
fn readback_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
    bytes_per_texel: usize,
) -> Vec<u8> {
    let unpadded = width as usize * bytes_per_texel;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize;
    let padded = ((unpadded + align - 1) / align) * align;
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("nprv3-pass-readback"),
        size: (padded * height as usize) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("nprv3-pass-readback-enc"),
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &staging,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded as u32),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(std::iter::once(encoder.finish()));
    let slice = staging.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    device.poll(wgpu::Maintain::Wait);
    let _ = rx.recv();
    let mapped = slice.get_mapped_range();
    let mut out = vec![0u8; unpadded * height as usize];
    for y in 0..height as usize {
        out[y * unpadded..(y + 1) * unpadded]
            .copy_from_slice(&mapped[y * padded..y * padded + unpadded]);
    }
    drop(mapped);
    staging.unmap();
    out
}

/// Radical-inverse Halton sequence value in `(0, 1)` (K-REN17 TAA jitter).
pub(crate) fn halton(base: u32, mut index: u32) -> f32 {
    if index == 0 {
        index = 1;
    }
    let mut result = 0.0f32;
    let mut f = 1.0f32 / base as f32;
    while index > 0 {
        result += f * (index % base) as f32;
        index /= base;
        f /= base as f32;
    }
    result
}

/// Halton (2,3) sub-pixel jitter in NDC units for frame `index` (K-REN17).
pub(crate) fn halton_jitter(index: u32, width: u32, height: u32) -> (f32, f32) {
    let jx = (halton(2, index) - 0.5) * 2.0 / (width.max(1) as f32);
    let jy = (halton(3, index) - 0.5) * 2.0 / (height.max(1) as f32);
    (jx, jy)
}

/// IEEE-754 half-precision bits → f32 (for Rgba16Float G-buffer readback).
fn f16_to_f32_bits(h: u16) -> f32 {
    let sign = ((h >> 15) & 0x1) as u32;
    let exp = ((h >> 10) & 0x1f) as i32;
    let frac = (h & 0x3ff) as u32;
    let bits: u32 = if exp == 0 {
        if frac == 0 {
            sign << 31
        } else {
            // Subnormal half → normalize into f32.
            let mut e = -14i32;
            let mut f = frac;
            while f & 0x400 == 0 {
                f <<= 1;
                e -= 1;
            }
            f &= 0x3ff;
            (sign << 31) | (((e + 127) as u32) << 23) | (f << 13)
        }
    } else if exp == 31 {
        (sign << 31) | (0xff << 23) | (frac << 13)
    } else {
        (sign << 31) | (((exp - 15 + 127) as u32) << 23) | (frac << 13)
    };
    f32::from_bits(bits)
}
