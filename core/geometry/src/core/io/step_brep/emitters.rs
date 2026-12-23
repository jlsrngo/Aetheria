use crate::analytic::{ortho_ref_dir, AnalyticSurface};
use crate::math::Vec3;
use std::fmt::Write as _;

use super::types::StepSolidInfo;
use super::writer::{step_escape_str, StepWriter};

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

    let n_oe0 = w.oriented_edge(ec_front, true);
    let n_oe1 = w.oriented_edge(ec_back, true);
    let n_el = w.edge_loop(&[n_oe0, n_oe1]);
    let n_fb = w.face_bound(n_el, true);
    let f_north = w.advanced_face(&[n_fb], surf_id, same_sense);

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

    let (_, v_o0) = w.vertex_point(center + x * (major_r + minor_r));
    let (_, v_o1) = w.vertex_point(center - x * (major_r + minor_r));
    let (_, v_i0) = w.vertex_point(center + x * (major_r - minor_r));
    let (_, v_i1) = w.vertex_point(center - x * (major_r - minor_r));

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

    let tc0 = center + x * major_r;
    let ec_m0_top = {
        let c = w.circle_curve(tc0, -y, x, minor_r);
        w.edge_curve(v_o0, v_i0, c)
    };
    let ec_m0_bot = {
        let c = w.circle_curve(tc0, -y, -x, minor_r);
        w.edge_curve(v_i0, v_o0, c)
    };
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

    let patches: [[(usize, bool); 4]; 4] = [
        [
            (ec_o_pos, true),
            (ec_m1_top, true),
            (ec_i_pos, false),
            (ec_m0_top, false),
        ],
        [
            (ec_o_neg, true),
            (ec_m0_top, true),
            (ec_i_neg, false),
            (ec_m1_top, false),
        ],
        [
            (ec_i_pos, true),
            (ec_m1_bot, true),
            (ec_o_pos, false),
            (ec_m0_bot, false),
        ],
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
