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

    /// K-SIM21: uploads a 3D smoke/fire voxel volume for GPU Texture3D raymarching.
    pub fn upload_sim_volume(
        &mut self,
        key: u64,
        grid: &crate::pipeline::sim_render::SimVolumeGrid,
    ) -> Result<(), String> {
        self.gbuffer
            .upload_sim_volume(&self.device, &self.queue, key, grid)
    }

    /// K-SIM21: removes one uploaded 3D simulation volume.
    pub fn remove_sim_volume(&mut self, key: u64) {
        self.gbuffer.remove_sim_volume(key);
    }

    /// K-SIM21: clears all uploaded 3D simulation volumes.
    pub fn clear_sim_volumes(&mut self) {
        self.gbuffer.clear_sim_volumes();
    }

    /// K-REN19: splat count for `key` (0 when absent).
    pub fn splat_count(&self, key: u64) -> u32 {
        self.gbuffer.splat_count(key)
    }

    /// K-REN19: uploads hair-curve segments drawn over the NprV3 frame.
    pub fn upload_curves(
        &mut self,
        key: u64,
        segments: &[crate::pipeline::curves::CurveSegmentData],
    ) -> Result<(), String> {
        self.gbuffer.upload_curves(&self.device, key, segments)
    }

    /// K-REN19: removes a curve set.
    pub fn remove_curves(&mut self, key: u64) {
        self.gbuffer.remove_curves(key);
    }

    /// K-REN19: curve segment count for `key` (0 when absent).
    pub fn curve_count(&self, key: u64) -> u32 {
        self.gbuffer.curve_count(key)
    }

    /// K-GP1: uploads Grease Pencil stroke segments drawn over the frame.
    pub fn upload_gp_strokes(
        &mut self,
        key: u64,
        segments: &[crate::pipeline::gp_strokes::GpStrokeSegmentData],
    ) -> Result<(), String> {
        self.gbuffer.upload_gp_strokes(&self.device, key, segments)
    }

    /// K-GP1: removes a GP stroke set.
    pub fn remove_gp_strokes(&mut self, key: u64) {
        self.gbuffer.remove_gp_strokes(key);
    }

    /// K-GP1: GP stroke segment count for `key` (0 when absent).
    pub fn gp_stroke_count(&self, key: u64) -> u32 {
        self.gbuffer.gp_stroke_count(key)
    }

    /// K-GP3: replaces the GP light pool used by lit strokes.
    pub fn set_gp_lights(&mut self, lights: &[crate::pipeline::gp_strokes::GpLight]) {
        self.gbuffer.set_gp_lights(lights);
    }

    /// K-GP5: uploads GP fill vertices drawn under the strokes.
    pub fn upload_gp_fills(
        &mut self,
        key: u64,
        verts: &[crate::pipeline::gp_strokes::GpFillVertex],
    ) -> Result<(), String> {
        self.gbuffer.upload_gp_fills(&self.device, key, verts)
    }

    /// K-GP5: removes a GP fill set.
    pub fn remove_gp_fills(&mut self, key: u64) {
        self.gbuffer.remove_gp_fills(key);
    }

    /// K-GP5: GP fill vertex count for `key` (0 when absent).
    pub fn gp_fill_count(&self, key: u64) -> u32 {
        self.gbuffer.gp_fill_count(key)
    }

    /// K-GP6: uploads one GP layer (segments + fills + blend mode);
    /// layers composite in key order.
    pub fn upload_gp_layer(
        &mut self,
        key: u64,
        segments: &[crate::pipeline::gp_strokes::GpStrokeSegmentData],
        fills: &[crate::pipeline::gp_strokes::GpFillVertex],
        blend: crate::pipeline::gp_strokes::GpBlendMode,
    ) -> Result<(), String> {
        self.gbuffer.upload_gp_layer(&self.device, key, segments, fills, blend)
    }

    /// K-GP6: removes one GP layer set.
    pub fn remove_gp_layer(&mut self, key: u64) {
        self.gbuffer.remove_gp_layer(key);
    }

    /// K-GP6: uploads a mask-source set (rendered only as a mask).
    pub fn upload_gp_mask_source(
        &mut self,
        key: u64,
        segments: &[crate::pipeline::gp_strokes::GpStrokeSegmentData],
        fills: &[crate::pipeline::gp_strokes::GpFillVertex],
    ) -> Result<(), String> {
        self.gbuffer.upload_gp_mask_source(&self.device, key, segments, fills)
    }

    /// K-GP6: removes a mask-source set.
    pub fn remove_gp_mask_source(&mut self, key: u64) {
        self.gbuffer.remove_gp_mask_source(key);
    }

    /// K-GP6: uploads a layer with an optional mask `(source_key, invert)`.
    pub fn upload_gp_layer_masked(
        &mut self,
        key: u64,
        segments: &[crate::pipeline::gp_strokes::GpStrokeSegmentData],
        fills: &[crate::pipeline::gp_strokes::GpFillVertex],
        blend: crate::pipeline::gp_strokes::GpBlendMode,
        mask: Option<(u64, bool)>,
    ) -> Result<(), String> {
        self.gbuffer
            .upload_gp_layer_masked(&self.device, key, segments, fills, blend, mask)
    }

    /// K-GP6: uploads a layer with zero or more masks `[(source_key, invert)]`.
    pub fn upload_gp_layer_multi_masked(
        &mut self,
        key: u64,
        segments: &[crate::pipeline::gp_strokes::GpStrokeSegmentData],
        fills: &[crate::pipeline::gp_strokes::GpFillVertex],
        blend: crate::pipeline::gp_strokes::GpBlendMode,
        masks: &[(u64, bool)],
    ) -> Result<(), String> {
        self.gbuffer
            .upload_gp_layer_multi_masked(&self.device, key, segments, fills, blend, masks)
    }

    /// K-GP2: sets the per-layer model transform matrix used for object-aligned
    /// dots/squares and layer point/fill transformation.
    pub fn set_gp_layer_model(&mut self, key: u64, model: Mat4) {
        self.gbuffer.set_gp_layer_model(key, model);
    }

    /// K-GP2: clears the per-layer model transform matrix (reverts to identity).
    pub fn remove_gp_layer_model(&mut self, key: u64) {
        self.gbuffer.remove_gp_layer_model(key);
    }

    /// K-GP16: sets the per-layer image-space shader FX stack applied before compositing.
    pub fn set_gp_layer_shader_fx(
        &mut self,
        key: u64,
        fx: impl AsRef<[crate::pipeline::gp_fx::GpuGpShaderFx]>,
    ) {
        self.gbuffer.set_gp_layer_shader_fx(key, fx);
    }

    /// K-GP16: clears the per-layer image-space shader FX stack.
    pub fn remove_gp_layer_shader_fx(&mut self, key: u64) {
        self.gbuffer.remove_gp_layer_shader_fx(key);
    }

    /// Uploads (or clears) optional RGBA8 sRGB stroke/fill bitmap textures for a GP layer.
    pub fn upload_gp_layer_textures(
        &mut self,
        key: u64,
        stroke_tex: Option<(&[u8], u32, u32)>,
        fill_tex: Option<(&[u8], u32, u32)>,
    ) {
        self.gbuffer
            .upload_gp_layer_textures(&self.device, &self.queue, key, stroke_tex, fill_tex);
    }

    /// K-REN19: uploads a point cloud via the splat pass (tiny sigma billboards).
    pub fn upload_point_cloud(
        &mut self,
        key: u64,
        points: &[[f32; 3]],
        size_m: f32,
        color: [f32; 4],
    ) -> Result<(), String> {
        let splats: Vec<crate::pipeline::gsplat::SplatData> = points
            .iter()
            .map(|p| crate::pipeline::gsplat::SplatData::new(*p, [size_m, size_m, size_m], color))
            .collect();
        self.gbuffer.upload_splats(&self.device, key, &splats)
    }
}
