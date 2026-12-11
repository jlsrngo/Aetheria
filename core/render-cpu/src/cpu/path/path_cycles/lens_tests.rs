use super::*;

#[test]
fn triangular_aperture_rotates_and_stretches_the_ray_origin() {
    let mut camera = Camera {
        pos: Vec3::ZERO,
        f_stop: 1.0,
        focus_distance: 3.0,
        aperture_blades: 3,
        ..Camera::default()
    };
    let ray = |cam: &Camera| {
        generate_camera_ray(
            cam,
            0,
            0,
            1,
            1,
            Vec2::new(0.5, 0.5),
            Vec2::new(0.25, 0.5),
            Vec3::X,
            Vec3::Y,
            Vec3::Z,
            0.5,
            0.5,
        )
    };
    // The midpoint of the first triangle's outer edge lies on the x axis,
    // at its apothem (half the circumradius). The radial CDF is quadratic.
    let expected = camera.aperture_radius() * 0.5 * 0.75_f32.sqrt();
    let first = ray(&camera);
    assert!((first.origin - Vec3::X * expected).len() < 1e-6);
    camera.aperture_rotation = std::f32::consts::FRAC_PI_2;
    assert!((ray(&camera).origin - Vec3::Y * expected).len() < 1e-6);
    camera.aperture_rotation = 0.0;
    camera.aperture_ratio = 2.0;
    let stretched = ray(&camera);
    assert!((stretched.origin.x - 0.5 * expected).abs() < 1e-6);
    let focus = stretched.at(camera.focus_distance / stretched.dir.z);
    assert!((focus - Vec3::Z * camera.focus_distance).len() < 1e-6);
}
