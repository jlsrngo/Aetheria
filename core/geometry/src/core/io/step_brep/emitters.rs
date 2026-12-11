//! Full sphere/torus solid emitters.
use crate::analytic::{ortho_ref_dir, AnalyticSurface};
use crate::math::Vec3;
use std::fmt::Write as _;

use super::types::StepSolidInfo;
use super::writer::{step_escape_str, StepWriter};

/// Emit a complete closed `SPHERICAL_SURFACE` solid as 2 hemispherical `ADVANCED_FACE`s sharing
/// 2 semicircular equatorial `CIRCLE` edges (zero closed edges, zero pole singularities).
#[expect(
    clippy::too_many_arguments,
    reason = "STEP curve emission takes surface pair, witness endpoints, and writer state"
)]
pub(crate) fn emit_full_sphere_solid(
    w: &mut StepWriter<'_>,
    solid_name: &str,
    center: Vec3,
    axis: Vec3,
    ref_dir: Vec3,
    radius: f64,
    same_sense: bool,
    mat_id: u16,
) -> StepSolidInfo {
    let z = axis.normalized();
    let x = ortho_ref_dir(z, Some(ref_dir));
    let (_, v_pos) = w.vertex_point(center + x * radius);
    let (_, v_neg) = w.vertex_point(center - x * radius);

    // Front semicircle (+X -> +Y -> -X) and back semicircle (-X -> -Y -> +X), both CCW around +Z.
    let c_front = w.circle_curve(center, z, x, radius);
    let c_back = w.circle_curve(center, z, -x, radius);
    let ec_front = w.edge_curve(v_pos, v_neg, c_front);
    let ec_back = w.edge_curve(v_neg, v_pos, c_back);

    let surf_id = w.surface(&AnalyticSurface::Sphere {
        center,
        axis: z,
        ref_dir: x,
        radius,
    });

    // North hemisphere: outer loop winds CCW around +Z (front .T., back .T.).
    let n_oe0 = w.oriented_edge(ec_front, true);
    let n_oe1 = w.oriented_edge(ec_back, true);
    let n_el = w.edge_loop(&[n_oe0, n_oe1]);
    let n_fb = w.face_bound(n_el, true);
    let f_north = w.advanced_face(&[n_fb], surf_id, same_sense);

    // South hemisphere: outer loop winds CW around +Z (back .F., front .F.).
    let s_oe0 = w.oriented_edge(ec_back, false);
    let s_oe1 = w.oriented_edge(ec_front, false);
    let s_el = w.edge_loop(&[s_oe0, s_oe1]);
    let s_fb = w.face_bound(s_el, true);
    let f_south = w.advanced_face(&[s_fb], surf_id, same_sense);

    let sh_id = w.alloc();
    let msb_id = w.alloc();
    let _ = writeln!(w.out, "#{sh_id}=CLOSED_SHELL('',(#{f_north},#{f_south}));");
    let _ = writeln!(
        w.out,
        "#{msb_id}=MANIFOLD_SOLID_BREP('{}',#{sh_id});",
        step_escape_str(solid_name)
    );
    StepSolidInfo {
        msb_id,
        face_mats: vec![(f_north, mat_id), (f_south, mat_id)],
    }
}

/// Emit a complete closed `TOROIDAL_SURFACE` solid as 4 clean quadrant `ADVANCED_FACE`s bounded by
/// 8 semicircular `CIRCLE` arcs (4 equatorial + 4 meridional) sharing 4 `VERTEX_POINT`s.
#[expect(
    clippy::too_many_arguments,
    reason = "STEP curve emission takes surface pair, witness endpoints, and writer state"
)]
pub(crate) fn emit_full_torus_solid(
    w: &mut StepWriter<'_>,
    solid_name: &str,
    center: Vec3,
    axis: Vec3,
    ref_dir: Vec3,
    major_r: f64,
    minor_r: f64,
    same_sense: bool,
    mat_id: u16,
) -> StepSolidInfo {
    let z = axis.normalized();
    let x = ortho_ref_dir(z, Some(ref_dir));
    let y = z.cross(x).normalized();

    // 4 vertices at (u in {0, pi}, v in {0, pi}):
    // v_o0 = (u=0, outer), v_o1 = (u=pi, outer), v_i0 = (u=0, inner), v_i1 = (u=pi, inner).
    let (_, v_o0) = w.vertex_point(center + x * (major_r + minor_r));
    let (_, v_o1) = w.vertex_point(center - x * (major_r + minor_r));
    let (_, v_i0) = w.vertex_point(center + x * (major_r - minor_r));
    let (_, v_i1) = w.vertex_point(center - x * (major_r - minor_r));

    // 4 equatorial semicircular arcs (CCW around +Z):
    let ec_o_pos = {
        let c = w.circle_curve(center, z, x, major_r + minor_r);
        w.edge_curve(v_o0, v_o1, c)
    };
    let ec_o_neg = {
        let c = w.circle_curve(center, z, -x, major_r + minor_r);
        w.edge_curve(v_o1, v_o0, c)
    };
    let ec_i_pos = {
        let c = w.circle_curve(center, z, x, major_r - minor_r);
        w.edge_curve(v_i0, v_i1, c)
    };
    let ec_i_neg = {
        let c = w.circle_curve(center, z, -x, major_r - minor_r);
        w.edge_curve(v_i1, v_i0, c)
    };

    // 4 meridional semicircular tube cross-section arcs:
    // At u = 0 (tube center = center + x * major_r), plane normal = -y:
    //   increasing v goes +x -> +z -> -x (top half: v_o0 -> v_i0, bottom half: v_i0 -> v_o0).
    let tc0 = center + x * major_r;
    let ec_m0_top = {
        let c = w.circle_curve(tc0, -y, x, minor_r);
        w.edge_curve(v_o0, v_i0, c)
    };
    let ec_m0_bot = {
        let c = w.circle_curve(tc0, -y, -x, minor_r);
        w.edge_curve(v_i0, v_o0, c)
    };
    // At u = pi (tube center = center - x * major_r), plane normal = +y:
    //   increasing v goes -x -> +z -> +x (top half: v_o1 -> v_i1, bottom half: v_i1 -> v_o1).
    let tc1 = center - x * major_r;
    let ec_m1_top = {
        let c = w.circle_curve(tc1, y, -x, minor_r);
        w.edge_curve(v_o1, v_i1, c)
    };
    let ec_m1_bot = {
        let c = w.circle_curve(tc1, y, x, minor_r);
        w.edge_curve(v_i1, v_o1, c)
    };

    let surf_id = w.surface(&AnalyticSurface::Torus {
        center,
        axis: z,
        ref_dir: x,
        major_radius: major_r,
        minor_radius: minor_r,
    });

    // 4 patches covering (u in [0,pi] / [pi,2pi]) × (v in [0,pi] top / [pi,2pi] bottom),
    // oriented CCW around outward normal (du × dv -> +u then +v then -u then -v):
    let patches: [[(usize, bool); 4]; 4] = [
        // u in [0, pi], v in [0, pi] (top-front): v_o0 -> v_o1 -> v_i1 -> v_i0 -> v_o0
        [
            (ec_o_pos, true),
            (ec_m1_top, true),
            (ec_i_pos, false),
            (ec_m0_top, false),
        ],
        // u in [pi, 2pi], v in [0, pi] (top-back): v_o1 -> v_o0 -> v_i0 -> v_i1 -> v_o1
        [
            (ec_o_neg, true),
            (ec_m0_top, true),
            (ec_i_neg, false),
            (ec_m1_top, false),
        ],
        // u in [0, pi], v in [pi, 2pi] (bot-front): v_i0 -> v_i1 -> v_o1 -> v_o0 -> v_i0
        [
            (ec_i_pos, true),
            (ec_m1_bot, true),
            (ec_o_pos, false),
            (ec_m0_bot, false),
        ],
        // u in [pi, 2pi], v in [pi, 2pi] (bot-back): v_i1 -> v_i0 -> v_o0 -> v_o1 -> v_i1
        [
            (ec_i_neg, true),
            (ec_m0_bot, true),
            (ec_o_neg, false),
            (ec_m1_bot, false),
        ],
    ];

    let mut f_ids = Vec::with_capacity(4);
    for edges in patches {
        let oe: Vec<usize> = edges
            .iter()
            .map(|&(ec, ss)| w.oriented_edge(ec, ss))
            .collect();
        let el = w.edge_loop(&oe);
        let fb = w.face_bound(el, true);
        f_ids.push(w.advanced_face(&[fb], surf_id, same_sense));
    }

    let sh_id = w.alloc();
    let msb_id = w.alloc();
    let f_list: Vec<String> = f_ids.iter().map(|id| format!("#{id}")).collect();
    let _ = writeln!(w.out, "#{sh_id}=CLOSED_SHELL('',({}));", f_list.join(","));
    let _ = writeln!(
        w.out,
        "#{msb_id}=MANIFOLD_SOLID_BREP('{}',#{sh_id});",
        step_escape_str(solid_name)
    );
    StepSolidInfo {
        msb_id,
        face_mats: f_ids.into_iter().map(|id| (id, mat_id)).collect(),
    }
}
