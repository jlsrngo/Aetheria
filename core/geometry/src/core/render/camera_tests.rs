use super::*;
use crate::primitives::make_box;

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
