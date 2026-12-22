//! Clean Forma Core <-> Aetheria Motion Integration Bridge (`forma_bridge.rs`).
//!
//! Preserves strict separation of responsibilities:
//! - Forma Core constructs & validates 3D geometry (`PolyMesh`).
//! - Aetheria Motion converts a Forma `PolyMesh` directly into `JoltShape::TriangleMesh`
//!   and mass-calibrated `BodyCreationSettings` inside `JoltPhysicsSystem`.

use crate::core::jolt_physics::{BodyCreationSettings, BroadPhaseLayer, JoltShape, MotionType};
use geometry::core::PolyMesh;
use glam::{Quat, Vec3};

/// Builds a `JoltShape::TriangleMesh` + tight AABB directly from a Forma `PolyMesh`.
pub fn collider_from_forma_mesh(mesh: &PolyMesh) -> Result<JoltShape, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("collider_from_forma_mesh: empty Forma PolyMesh".into());
    }
    let mut tris = Vec::with_capacity(mesh.faces.len() * 2);
    let mut mn = Vec3::splat(f32::INFINITY);
    let mut mx = Vec3::splat(f32::NEG_INFINITY);
    for fi in 0..mesh.faces.len() {
        for [i0, i1, i2] in mesh.triangulate_face(fi) {
            let p0 = mesh.verts[i0];
            let p1 = mesh.verts[i1];
            let p2 = mesh.verts[i2];
            let v0 = Vec3::new(p0.x as f32, p0.y as f32, p0.z as f32);
            let v1 = Vec3::new(p1.x as f32, p1.y as f32, p1.z as f32);
            let v2 = Vec3::new(p2.x as f32, p2.y as f32, p2.z as f32);
            mn = mn.min(v0).min(v1).min(v2);
            mx = mx.max(v0).max(v1).max(v2);
            tris.push([v0, v1, v2]);
        }
    }
    Ok(JoltShape::TriangleMesh {
        tris,
        aabb_min: mn,
        aabb_max: mx,
    })
}

/// Blow & Binstock (2004) exact single-pass O(F) polyhedral mass & diagonal inertia about CoM
/// for any watertight `geometry::core::PolyMesh`.
fn exact_polyhedral_mass_inertia(mesh: &PolyMesh, density: f64) -> Option<(f64, [f64; 3])> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return None;
    }
    let inv_n = 1.0 / (mesh.verts.len() as f64);
    let mut pref = geometry::core::math::Vec3::ZERO;
    for &v in &mesh.verts {
        pref += v;
    }
    pref = pref * inv_n;

    let mut vol = 0.0f64;
    let mut m1 = geometry::core::math::Vec3::ZERO;
    let mut cov_diag = [0.0f64; 3];
    for fi in 0..mesh.faces.len() {
        for [i0, i1, i2] in mesh.triangulate_face(fi) {
            let a = mesh.verts[i0] - pref;
            let b = mesh.verts[i1] - pref;
            let c = mesh.verts[i2] - pref;
            let d = a.dot(b.cross(c));
            let vi = d / 6.0;
            vol += vi;
            m1 += (a + b + c) * (0.25 * vi);
            // Canonical tetrahedron covariance diagonal: (1/60)*(a^2+b^2+c^2) + (1/120)*(2ab+2bc+2ca)
            let cxx =
                (a.x * a.x + b.x * b.x + c.x * c.x + a.x * b.x + b.x * c.x + c.x * a.x) / 60.0;
            let cyy =
                (a.y * a.y + b.y * b.y + c.y * c.y + a.y * b.y + b.y * c.y + c.y * a.y) / 60.0;
            let czz =
                (a.z * a.z + b.z * b.z + c.z * c.z + a.z * b.z + b.z * c.z + c.z * a.z) / 60.0;
            cov_diag[0] += d * cxx;
            cov_diag[1] += d * cyy;
            cov_diag[2] += d * czz;
        }
    }
    if vol.abs() < 1e-12 {
        return None;
    }
    let sign = if vol < 0.0 { -1.0 } else { 1.0 };
    vol *= sign;
    m1 = m1 * sign;
    for c in &mut cov_diag {
        *c *= sign;
    }
    let com = m1 * (1.0 / vol);
    // Parallel-axis shift to center of mass
    let c_xx = (cov_diag[0] - vol * com.x * com.x).max(0.0);
    let c_yy = (cov_diag[1] - vol * com.y * com.y).max(0.0);
    let c_zz = (cov_diag[2] - vol * com.z * com.z).max(0.0);
    let mass = density * vol;
    let ix = density * (c_yy + c_zz);
    let iy = density * (c_xx + c_zz);
    let iz = density * (c_xx + c_yy);
    Some((mass, [ix, iy, iz]))
}

/// Converts a Forma `PolyMesh` directly into a `BodyCreationSettings` (static collider or dynamic
/// rigid body) for `JoltPhysicsSystem`, computing exact Blow & Binstock (2004) polyhedral mass and
/// inertia tensor directly from `PolyMesh`.
pub fn rigid_body_from_forma_mesh(
    id: impl Into<String>,
    mesh: &PolyMesh,
    density: f32,
    initial_pos: Vec3,
    is_static: bool,
) -> Result<BodyCreationSettings, String> {
    let shape = collider_from_forma_mesh(mesh)?;
    let dens = density.max(1e-3) as f64;
    let (mass, inv_inertia) = if is_static {
        (0.0, None)
    } else if let Some((m_exact, i_diag)) = exact_polyhedral_mass_inertia(mesh, dens) {
        let m = (m_exact as f32).max(0.05);
        let inv_i = Vec3::new(
            1.0 / (i_diag[0] as f32).max(1e-6),
            1.0 / (i_diag[1] as f32).max(1e-6),
            1.0 / (i_diag[2] as f32).max(1e-6),
        );
        (m, Some(inv_i))
    } else {
        let inv = geometry::core::MeshInvariants::compute(mesh);
        let vol = (inv.volume as f32).max(1e-5);
        let m = (density.max(1e-3) * vol).max(0.05);
        let sz = mesh.aabb().size();
        let sx = (sz.x as f32).max(0.02);
        let sy = (sz.y as f32).max(0.02);
        let sz_f = (sz.z as f32).max(0.02);
        let ix = (m / 12.0) * (sy * sy + sz_f * sz_f);
        let iy = (m / 12.0) * (sx * sx + sz_f * sz_f);
        let iz = (m / 12.0) * (sx * sx + sy * sy);
        (
            m,
            Some(Vec3::new(
                1.0 / ix.max(1e-6),
                1.0 / iy.max(1e-6),
                1.0 / iz.max(1e-6),
            )),
        )
    };
    Ok(BodyCreationSettings {
        label: id.into(),
        shape,
        position: initial_pos,
        rotation: Quat::IDENTITY,
        motion_type: if is_static {
            MotionType::Static
        } else {
            MotionType::Dynamic
        },
        layer: if is_static {
            BroadPhaseLayer::NonMoving
        } else {
            BroadPhaseLayer::Moving
        },
        mass,
        friction: 0.55,
        restitution: 0.35,
        linear_damping: 0.01,
        angular_damping: 0.03,
        gravity_factor: if is_static { 0.0 } else { 1.0 },
        local_inv_inertia_override: inv_inertia,
        start_deactivated: false,
        collision_collections: 0,
        sleep_linear_threshold: 0.05,
        sleep_angular_threshold: 0.05,
        ccd_enabled: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::physics::ClothSim;

    #[test]
    fn exact_polyhedral_inertia_matches_analytical_off_origin_forma_box() {
        let mut poly = geometry::core::primitives::make_box(2.0, 1.0, 0.5, 1);
        // Shift far off-origin to verify Blow & Binstock parallel-axis centering
        poly.translate(geometry::core::math::Vec3::new(12.5, -4.0, 7.25));
        let density = 1000.0f32;
        let rb = rigid_body_from_forma_mesh("box", &poly, density, Vec3::ZERO, false)
            .expect("rigid body");
        // Volume = 2 * 1 * 0.5 = 1.0 => mass = 1000.0
        assert!((rb.mass - 1000.0).abs() < 1.0, "mass={}", rb.mass);
        // Analytical principal moments about CoM:
        // Ix = M*(b^2+c^2)/12 = 1000*(1 + 0.25)/12 = 104.1667
        // Iy = M*(a^2+c^2)/12 = 1000*(4 + 0.25)/12 = 354.1667
        // Iz = M*(a^2+b^2)/12 = 1000*(4 + 1)/12    = 416.6667
        let inv_i = rb
            .local_inv_inertia_override
            .expect("polyhedral inv inertia");
        let ix = 1.0 / inv_i.x;
        let iy = 1.0 / inv_i.y;
        let iz = 1.0 / inv_i.z;
        assert!((ix - 104.1667).abs() < 1.5, "ix={ix}");
        assert!((iy - 354.1667).abs() < 2.0, "iy={iy}");
        assert!((iz - 416.6667).abs() < 2.5, "iz={iz}");
    }

    #[test]
    fn cloth_sim_grid_drapes_via_xpbd_while_preserving_pins() {
        let origin = Vec3::new(0.0, 2.0, 0.0);
        let mut cloth = ClothSim::new_grid(origin, 5, 5, 0.2);
        let pin_a0 = cloth.positions[0];
        let pin_b0 = cloth.positions[4];
        for _ in 0..30 {
            cloth.step(1.0 / 60.0, Vec3::new(0.0, -9.81, 0.0), 4);
        }
        assert!(
            (cloth.positions[0] - pin_a0).length() < 1e-5,
            "pin 0 drifted"
        );
        assert!(
            (cloth.positions[4] - pin_b0).length() < 1e-5,
            "pin nx-1 drifted"
        );
        let free_bottom = cloth.positions[24];
        assert!(free_bottom.is_finite());
        assert!(
            free_bottom.y < origin.y - 0.15,
            "free cloth corner should drape under gravity, got y={}",
            free_bottom.y
        );
    }
}
