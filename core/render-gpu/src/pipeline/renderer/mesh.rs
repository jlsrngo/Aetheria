//! GPU mesh vertex/index buffer upload.
use super::prelude::*;
use super::*;

impl RigRenderer {
    pub fn has_mesh(&self, key: u64) -> bool {
        self.meshes.contains_key(&key)
    }

    pub fn upload_mesh(&mut self, key: u64, mesh: &MeshData) {
        let vbuf = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("rig-vbuf"),
                contents: bytemuck::cast_slice(&mesh.vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let ibuf = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("rig-ibuf"),
                contents: bytemuck::cast_slice(&mesh.indices),
                usage: wgpu::BufferUsages::INDEX,
            });
        let center = if mesh.vertices.is_empty() {
            Vec3::ZERO
        } else {
            let mut mn = Vec3::splat(f32::INFINITY);
            let mut mx = Vec3::splat(f32::NEG_INFINITY);
            for v in &mesh.vertices {
                let p = Vec3::from_array(v.pos);
                mn = mn.min(p);
                mx = mx.max(p);
            }
            if mn.is_finite() && mx.is_finite() {
                (mn + mx) * 0.5
            } else {
                Vec3::ZERO
            }
        };
        self.meshes.insert(
            key,
            GpuMesh {
                vbuf,
                ibuf,
                index_count: mesh.indices.len() as u32,
                center,
            },
        );
    }

    /// K-REN19: uploads (or replaces) a Gaussian splat set drawn over the
    /// NprV3 resolved frame. Empty sets remove the key.
    pub fn upload_splats(&mut self, key: u64, splats: &[crate::pipeline::gsplat::SplatData]) -> Result<(), String> {
        self.gbuffer.upload_splats(&self.device, key, splats)
    }

    /// K-REN19: removes a splat set.
    pub fn remove_splats(&mut self, key: u64) {
        self.gbuffer.remove_splats(key);
    }

    /// K-REN19: splat count for `key` (0 when absent).
    pub fn splat_count(&self, key: u64) -> u32 {
        self.gbuffer.splat_count(key)
    }
}
