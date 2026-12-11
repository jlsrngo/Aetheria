//! MSAA/depth/readback render-target (re)allocation.
use super::*;

impl RigRenderer {
    pub(crate) fn ensure_targets(&mut self, width: u32, height: u32) {
        if let Some(ref t) = self.targets {
            if t.width == width && t.height == height {
                return;
            }
        }
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let msaa_tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rig-msaa-color"),
            size,
            mip_level_count: 1,
            sample_count: MSAA_SAMPLES,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let resolve_tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rig-resolve-color"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let depth_tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rig-depth"),
            size,
            mip_level_count: 1,
            sample_count: MSAA_SAMPLES,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });

        let unpadded = width * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bytes_per_row = ((unpadded + align - 1) / align) * align;
        let readback_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("rig-readback-buf"),
            size: (padded_bytes_per_row as u64) * (height as u64),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        self.targets = Some(RenderTargets {
            width,
            height,
            msaa_view: msaa_tex.create_view(&wgpu::TextureViewDescriptor::default()),
            resolve_view: resolve_tex.create_view(&wgpu::TextureViewDescriptor::default()),
            resolve_tex,
            depth_view: depth_tex.create_view(&wgpu::TextureViewDescriptor::default()),
            readback_buf,
            padded_bytes_per_row,
        });
    }
}
