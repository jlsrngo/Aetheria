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
}
