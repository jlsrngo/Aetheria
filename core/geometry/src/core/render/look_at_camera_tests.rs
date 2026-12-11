use super::camera::Frame;
use super::*;
use crate::primitives::make_box;

fn camera() -> Camera {
    Camera {
        eye: [0., -5., 0.],
        target: [0.; 3],
        up: [0., 0., 1.],
        width: 200,
        height: 100,
        ortho_height: Some(4.),
        fov_y_degrees: None,
    }
}

#[test]
fn rectangular_camera_uses_vertical_span_or_vertical_fov() {
    let mut mesh = make_box(0.5, 0.5, 0.5, 0);
    for p in &mut mesh.verts {
        p.x += 1.0;
    }
    let mut c = camera();
    for (perspective, expected_x) in [(false, 125), (true, 110)] {
        if perspective {
            c.ortho_height = None;
            c.fov_y_degrees = Some(90.);
        }
        let png = render_camera_png_bytes(&mesh, &c).unwrap();
        assert_eq!(&png[16..24], &[0, 0, 0, 200, 0, 0, 0, 100]);
        RENDER_POOL.with(|pool| {
            let fb = pool.borrow();
            assert!(fb.zbuf[50 * fb.w + expected_x] < 2.);
            assert_eq!(fb.zbuf[50 * fb.w + 100], 2.);
        });
    }
    c.ortho_height = Some(4.);
    assert!(render_camera_png_bytes(&mesh, &c).is_err());
}

#[test]
fn free_camera_clips_geometry_behind_the_eye() {
    let mesh = make_box(2., 2., 2., 0);
    let mut c = camera();
    c.eye = [0., 0., 0.];
    c.target = [0., 1., 0.];
    c.ortho_height = None;
    c.fov_y_degrees = Some(60.);
    let frame = Frame::new(&c, &mesh).unwrap();
    let cut = frame.clip(&mesh).unwrap();
    assert!(!cut.faces.is_empty());
    assert!(cut
        .verts
        .iter()
        .all(|&p| frame.distance(p) >= frame.near - 1e-12));
    c.eye = [0., 4., 0.];
    c.target = [0., 5., 0.];
    render_camera_png_bytes(&mesh, &c).unwrap();
    RENDER_POOL.with(|p| assert!(p.borrow().zbuf.iter().all(|&d| d == 2.)));
}

#[test]
fn iso_places_the_positive_x_marker_on_the_right() {
    // Looking from (+X, -Y, +Z), +X projects to the right.
    // Render unlike boxes so a horizontal reflection changes the result.
    let mut mesh = make_box(1.0, 1.0, 1.0, 0);
    let mut marker = make_box(0.3, 0.3, 0.3, 0);
    for p in &mut marker.verts {
        p.x += 3.0;
    }
    mesh.append_mesh(&marker);
    render_view_png_bytes(&mesh, 256, "iso").unwrap();
    RENDER_POOL.with(|pool| {
        let fb = pool.borrow();
        let mut count = [0; 2];
        for (i, &depth) in fb.zbuf.iter().enumerate() {
            if depth < 2.0 {
                count[(i % fb.w >= fb.w / 2) as usize] += 1;
            }
        }
        assert!(count[1] > 100 && count[0] > 4 * count[1], "{count:?}");
    });
}
