    use super::*;
    use super::prelude::*;
    use crate::mesh::Vertex;
    use crate::render_settings::derive_cel_shadow;
    use crate::renderer::{RenderProfile, RigRenderer};
    use glam::Vec3;

    fn uv_sphere(r: f32, rings: u32, segs: u32) -> MeshData {
        let rings = rings.max(4);
        let segs = segs.max(6);
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        for iy in 0..=rings {
            let v = iy as f32 / rings as f32;
            let phi = v * std::f32::consts::PI;
            let (sp, cp) = phi.sin_cos();
            for ix in 0..=segs {
                let u = ix as f32 / segs as f32;
                let theta = u * std::f32::consts::TAU;
                let (st, ct) = theta.sin_cos();
                let nx = sp * ct;
                let ny = cp;
                let nz = sp * st;
                vertices.push(Vertex {
                    pos: [nx * r, ny * r, nz * r],
                    normal: [nx, ny, nz],
                    smooth_normal: [nx, ny, nz],
                    uv: [u, v],
                    tangent: [-st, 0.0, ct, 1.0],
                });
            }
        }
        let stride = segs + 1;
        for iy in 0..rings {
            for ix in 0..segs {
                let a = iy * stride + ix;
                let b = a + 1;
                let c = a + stride;
                let d = c + 1;
                indices.extend_from_slice(&[a, c, b, b, c, d]);
            }
        }
        let mut m = MeshData { vertices, indices };
        m.compute_welded_smooth_normals();
        m
    }

    fn ground_quad(width: f32, depth: f32) -> MeshData {
        let hw = width * 0.5;
        let hd = depth * 0.5;
        let v = |pos: [f32; 3], uv: [f32; 2]| Vertex {
            pos,
            normal: [0.0, 1.0, 0.0],
            smooth_normal: [0.0, 1.0, 0.0],
            uv,
            tangent: [1.0, 0.0, 0.0, 1.0],
        };
        MeshData {
            vertices: vec![
                v([-hw, 0.0, -hd], [0.0, 0.0]),
                v([hw, 0.0, -hd], [1.0, 0.0]),
                v([hw, 0.0, hd], [1.0, 1.0]),
                v([-hw, 0.0, hd], [0.0, 1.0]),
            ],
            indices: vec![0, 2, 1, 0, 3, 2],
        }
    }

    #[path = "tests_part1.rs"]
    mod tests_part1;
    #[path = "tests_part2.rs"]
    mod tests_part2;
