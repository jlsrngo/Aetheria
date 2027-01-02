use crate::math::Vec3;
use crate::mesh::PolyMesh;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WrapShellParams {
    pub z_min: Option<f64>,
    pub z_max: Option<f64>,
    pub x_min: Option<f64>,
    pub x_max: Option<f64>,
    pub y_min: Option<f64>,
    pub y_max: Option<f64>,
    pub offset: f64,
    pub thickness: f64,
    pub smooth_iters: usize,
    pub crease_rim: f32,
}

impl Default for WrapShellParams {
    fn default() -> Self {
        Self {
            z_min: None,
            z_max: None,
            x_min: None,
            x_max: None,
            y_min: None,
            y_max: None,
            offset: 0.006,
            thickness: 0.005,
            smooth_iters: 3,
            crease_rim: 0.75,
        }
    }
}

pub fn wrap_shell(
    target: &PolyMesh,
    params: &WrapShellParams,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if target.faces.is_empty() || target.verts.is_empty() {
        return Err("[CHECK] wrap_shell requires a non-empty target mesh".into());
    }
    if !params.offset.is_finite() {
        return Err("[CHECK] wrap_shell offset must be finite".into());
    }
    if !params.thickness.is_finite() || params.thickness <= 1e-5 {
        return Err("[CHECK] wrap_shell thickness must be positive and finite".into());
    }

    let mut out = PolyMesh::new();
    out.smooth_angle_deg = Some(75.0);
    let mut vmap: HashMap<usize, usize> = HashMap::new();

    for fi in 0..target.faces.len() {
        let f = &target.faces[fi];
        if f.verts.len() < 3 {
            continue;
        }
        let mut c = Vec3::ZERO;
        for &vi in &f.verts {
            c = c + target.verts[vi];
        }
        c = c * (1.0 / f.verts.len() as f64);
        if let Some(v) = params.z_min {
            if c.z < v {
                continue;
            }
        }
        if let Some(v) = params.z_max {
            if c.z > v {
                continue;
            }
        }
        if let Some(v) = params.x_min {
            if c.x < v {
                continue;
            }
        }
        if let Some(v) = params.x_max {
            if c.x > v {
                continue;
            }
        }
        if let Some(v) = params.y_min {
            if c.y < v {
                continue;
            }
        }
        if let Some(v) = params.y_max {
            if c.y > v {
                continue;
            }
        }
        let mut new_verts = smallvec::SmallVec::with_capacity(f.verts.len());
        for &vi in &f.verts {
            let nvi = *vmap.entry(vi).or_insert_with(|| out.add_vert(target.verts[vi]));
            new_verts.push(nvi);
        }
        out.add_face(new_verts, op_id, Some("wrap_shell"));
    }

    if out.faces.is_empty() {
        return Err("[CHECK] wrap_shell clip region matched zero faces".into());
    }

    if params.smooth_iters > 0 {
        crate::ops::taubin_smooth_in_place(&mut out, params.smooth_iters.min(20), 0.2863, -0.3008);
    }

    let mut vnorm = vec![Vec3::ZERO; out.verts.len()];
    for fi in 0..out.faces.len() {
        let fnrm = out.face_normal(fi);
        for &vi in &out.faces[fi].verts {
            vnorm[vi] = vnorm[vi] + fnrm;
        }
    }

    if params.offset.abs() > 1e-9 {
        for (vi, v) in out.verts.iter_mut().enumerate() {
            let n = vnorm[vi];
            let nl = n.len();
            if nl > 1e-9 {
                *v = *v + n * (params.offset / nl);
            }
        }
    }

    let thick_mesh = crate::core::deform::solidify_mesh_ex(
        &out,
        params.thickness,
        1.0,
        false,
        true,
        params.crease_rim > 0.0,
        op_id,
    )?;
    Ok(thick_mesh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::make_cylinder;
    use crate::invariants::MeshInvariants;

    #[test]
    fn wrap_shell_clips_offsets_and_solidifies_target() {
        let cyl = make_cylinder(0.10, 0.50, 24, 1);
        let shell = wrap_shell(
            &cyl,
            &WrapShellParams {
                z_min: Some(-0.12),
                z_max: Some(0.12),
                offset: 0.012,
                thickness: 0.008,
                smooth_iters: 2,
                ..Default::default()
            },
            2,
        )
        .expect("wrap shell");
        let inv = MeshInvariants::compute(&shell);
        assert!(inv.watertight && inv.non_manifold_edges == 0, "{inv:?}");
        let max_r = shell
            .verts
            .iter()
            .map(|v| (v.x * v.x + v.y * v.y).sqrt())
            .fold(0.0_f64, f64::max);
        assert!(max_r > 0.112, "expected offset outer radius > 0.112, got {max_r}");
    }
}
