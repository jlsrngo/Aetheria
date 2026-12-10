//! GPU vertex & indexed triangle mesh representation (`Vertex`, `MeshData`) for `aetheria-render`.
//!
//! Pure renderer data structure — zero geometry generation kernel inside `aetheria-render`.
//! All 3D geometry is constructed upstream by Sculta (`forma-core`) and converted into `MeshData`
//! at the engine bridge boundary.

use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use std::collections::HashMap;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    /// Averaged position-welded normal used by `outline.wgsl` so sharp corners never split or spike.
    pub smooth_normal: [f32; 3],
    pub uv: [f32; 2],
    /// MikkTSpace/glTF vertex tangent `(tx, ty, tz, handedness)`.
    pub tangent: [f32; 4],
}

#[derive(Debug, Clone)]
pub struct MeshData {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl MeshData {
    /// Recomputes welded `smooth_normal` per unique quantized position so inverted-hull outlines stay watertight.
    pub fn compute_welded_smooth_normals(&mut self) {
        let mut accum: HashMap<(i32, i32, i32), Vec3> = HashMap::with_capacity(self.vertices.len());
        let quant = |p: [f32; 3]| {
            (
                (p[0] * 10_000.0).round() as i32,
                (p[1] * 10_000.0).round() as i32,
                (p[2] * 10_000.0).round() as i32,
            )
        };
        for v in &self.vertices {
            let n = Vec3::from_array(v.normal);
            accum
                .entry(quant(v.pos))
                .and_modify(|acc| *acc += n)
                .or_insert(n);
        }
        for v in &mut self.vertices {
            if let Some(sum) = accum.get(&quant(v.pos)) {
                let n = sum.normalize_or_zero();
                if n.length_squared() > 1e-6 {
                    v.smooth_normal = n.to_array();
                } else {
                    v.smooth_normal = v.normal;
                }
            }
        }
    }

    pub fn compute_tangents(&mut self) {
        let n_verts = self.vertices.len();
        if n_verts == 0 {
            return;
        }
        let pos: Vec<[f32; 3]> = self.vertices.iter().map(|v| v.pos).collect();
        let nrm: Vec<[f32; 3]> = self.vertices.iter().map(|v| v.normal).collect();
        let uvs: Vec<[f32; 2]> = self.vertices.iter().map(|v| v.uv).collect();
        let tans = compute_uv_tangents(&pos, &nrm, &uvs, &self.indices);
        for (v, t) in self.vertices.iter_mut().zip(tans) {
            v.tangent = t;
        }
    }
}

/// Computes orthogonalized MikkTSpace-style vertex tangents `[tx, ty, tz, handedness]`
/// from triangle UV derivatives.
pub fn compute_uv_tangents(
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    uvs: &[[f32; 2]],
    indices: &[u32],
) -> Vec<[f32; 4]> {
    let n_verts = positions.len();
    let mut t_acc = vec![Vec3::ZERO; n_verts];
    let mut b_acc = vec![Vec3::ZERO; n_verts];
    for tri in indices.chunks_exact(3) {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if i0 >= n_verts || i1 >= n_verts || i2 >= n_verts {
            continue;
        }
        let p0 = Vec3::from_array(positions[i0]);
        let p1 = Vec3::from_array(positions[i1]);
        let p2 = Vec3::from_array(positions[i2]);
        let uv0 = uvs.get(i0).copied().unwrap_or([0.0, 0.0]);
        let uv1 = uvs.get(i1).copied().unwrap_or([0.0, 0.0]);
        let uv2 = uvs.get(i2).copied().unwrap_or([0.0, 0.0]);
        let dp1 = p1 - p0;
        let dp2 = p2 - p0;
        let du1 = uv1[0] - uv0[0];
        let dv1 = uv1[1] - uv0[1];
        let du2 = uv2[0] - uv0[0];
        let dv2 = uv2[1] - uv0[1];
        let det = du1 * dv2 - du2 * dv1;
        if det.abs() <= 1e-12 {
            continue;
        }
        let inv = 1.0 / det;
        let t_dir = (dp1 * dv2 - dp2 * dv1) * inv;
        let b_dir = (dp2 * du1 - dp1 * du2) * inv;
        for idx in [i0, i1, i2] {
            t_acc[idx] += t_dir;
            b_acc[idx] += b_dir;
        }
    }
    (0..n_verts)
        .map(|i| {
            let n = normals
                .get(i)
                .map(|&a| Vec3::from_array(a).normalize_or_zero())
                .unwrap_or(Vec3::Y);
            let n = if n.length_squared() > 1e-6 {
                n
            } else {
                Vec3::Y
            };
            let t_raw = t_acc[i];
            let mut t = t_raw - n * n.dot(t_raw);
            if t.length_squared() > 1e-10 {
                t = t.normalize();
                let w = if n.cross(t).dot(b_acc[i]) < 0.0 {
                    -1.0
                } else {
                    1.0
                };
                [t.x, t.y, t.z, w]
            } else {
                let ref_axis = if n.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
                let ft = ref_axis.cross(n).normalize_or_zero();
                let ft = if ft.length_squared() > 1e-6 {
                    ft
                } else {
                    Vec3::X
                };
                [ft.x, ft.y, ft.z, 1.0]
            }
        })
        .collect()
}
