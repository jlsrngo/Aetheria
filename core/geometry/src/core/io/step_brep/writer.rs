//! STEP entity writer (ids, points, directions, surfaces, curves, topology).
use crate::analytic::{ortho_ref_dir, AnalyticSurface};
use crate::math::Vec3;
use std::fmt::Write as _;

pub(crate) struct StepWriter<'a> {
    pub(crate) out: &'a mut String,
    pub(crate) next_id: &'a mut usize,
}

impl<'a> StepWriter<'a> {
    #[inline]
    pub(crate) fn alloc(&mut self) -> usize {
        let id = *self.next_id;
        *self.next_id += 1;
        id
    }

    pub(crate) fn point(&mut self, p: Vec3) -> usize {
        let id = self.alloc();
        let _ = writeln!(
            self.out,
            "#{id}=CARTESIAN_POINT('',({:.8},{:.8},{:.8}));",
            clean_zero(p.x),
            clean_zero(p.y),
            clean_zero(p.z),
        );
        id
    }

    pub(crate) fn direction(&mut self, d: Vec3) -> usize {
        let u = if d.len_sq() > 1e-24 {
            d.normalized()
        } else {
            Vec3::X
        };
        let id = self.alloc();
        let _ = writeln!(
            self.out,
            "#{id}=DIRECTION('',({:.8},{:.8},{:.8}));",
            clean_zero(u.x),
            clean_zero(u.y),
            clean_zero(u.z),
        );
        id
    }

    pub(crate) fn axis2(&mut self, origin: Vec3, axis: Vec3, ref_dir: Vec3) -> usize {
        let a = if axis.len_sq() > 1e-24 {
            axis.normalized()
        } else {
            Vec3::Z
        };
        let r = ortho_ref_dir(a, Some(ref_dir));
        let p_id = self.point(origin);
        let a_id = self.direction(a);
        let r_id = self.direction(r);
        let ax_id = self.alloc();
        let _ = writeln!(
            self.out,
            "#{ax_id}=AXIS2_PLACEMENT_3D('',#{p_id},#{a_id},#{r_id});"
        );
        ax_id
    }

    pub(crate) fn vertex_point(&mut self, p: Vec3) -> (usize, usize) {
        let cp_id = self.point(p);
        let vp_id = self.alloc();
        let _ = writeln!(self.out, "#{vp_id}=VERTEX_POINT('',#{cp_id});");
        (cp_id, vp_id)
    }

    pub(crate) fn surface(&mut self, surf: &AnalyticSurface) -> usize {
        match *surf {
            AnalyticSurface::Plane {
                origin,
                normal,
                ref_dir,
            } => {
                let ax = self.axis2(origin, normal, ref_dir);
                let id = self.alloc();
                let _ = writeln!(self.out, "#{id}=PLANE('',#{ax});");
                id
            }
            AnalyticSurface::Cylinder {
                origin,
                axis,
                ref_dir,
                radius,
            } => {
                let ax = self.axis2(origin, axis, ref_dir);
                let id = self.alloc();
                let _ = writeln!(
                    self.out,
                    "#{id}=CYLINDRICAL_SURFACE('',#{ax},{radius:.10});"
                );
                id
            }
            AnalyticSurface::Cone {
                origin,
                axis,
                ref_dir,
                base_radius,
                semi_angle,
            } => {
                let ax = self.axis2(origin, axis, ref_dir);
                let id = self.alloc();
                let _ = writeln!(
                    self.out,
                    "#{id}=CONICAL_SURFACE('',#{ax},{base_radius:.10},{semi_angle:.10});"
                );
                id
            }
            AnalyticSurface::Sphere {
                center,
                axis,
                ref_dir,
                radius,
            } => {
                let ax = self.axis2(center, axis, ref_dir);
                let id = self.alloc();
                let _ = writeln!(self.out, "#{id}=SPHERICAL_SURFACE('',#{ax},{radius:.10});");
                id
            }
            AnalyticSurface::Torus {
                center,
                axis,
                ref_dir,
                major_radius,
                minor_radius,
            } => {
                let ax = self.axis2(center, axis, ref_dir);
                let id = self.alloc();
                let _ = writeln!(
                    self.out,
                    "#{id}=TOROIDAL_SURFACE('',#{ax},{major_radius:.10},{minor_radius:.10});"
                );
                id
            }
        }
    }

    pub(crate) fn line_curve(&mut self, cp_start: usize, p_start: Vec3, p_end: Vec3) -> usize {
        let diff = p_end - p_start;
        let dir_id = self.direction(diff);
        let vec_id = self.alloc();
        let _ = writeln!(self.out, "#{vec_id}=VECTOR('',#{dir_id},1.0);");
        let line_id = self.alloc();
        let _ = writeln!(self.out, "#{line_id}=LINE('',#{cp_start},#{vec_id});");
        line_id
    }

    pub(crate) fn circle_curve(
        &mut self,
        center: Vec3,
        axis: Vec3,
        ref_dir: Vec3,
        radius: f64,
    ) -> usize {
        let ax = self.axis2(center, axis, ref_dir);
        let id = self.alloc();
        let _ = writeln!(self.out, "#{id}=CIRCLE('',#{ax},{radius:.10});");
        id
    }

    pub(crate) fn ellipse_curve(
        &mut self,
        center: Vec3,
        axis: Vec3,
        major_dir: Vec3,
        semi_major: f64,
        semi_minor: f64,
    ) -> usize {
        let ax = self.axis2(center, axis, major_dir);
        let id = self.alloc();
        let _ = writeln!(
            self.out,
            "#{id}=ELLIPSE('',#{ax},{semi_major:.10},{semi_minor:.10});"
        );
        id
    }

    pub(crate) fn bspline_cubic_curve(
        &mut self,
        ctrl_pts: &[Vec3],
        knots: &[f64],
        mults: &[usize],
        closed: bool,
    ) -> usize {
        let mut cp_ids = Vec::with_capacity(ctrl_pts.len());
        for &p in ctrl_pts {
            cp_ids.push(self.point(p));
        }
        let cp_list: Vec<String> = cp_ids.iter().map(|id| format!("#{id}")).collect();
        let mult_list: Vec<String> = mults.iter().map(|m| m.to_string()).collect();
        let knot_list: Vec<String> = knots.iter().map(|u| format!("{u:.10}")).collect();
        let closed_flag = if closed { ".T." } else { ".F." };
        let id = self.alloc();
        let _ = writeln!(
            self.out,
            "#{id}=B_SPLINE_CURVE_WITH_KNOTS('',3,({}),.UNSPECIFIED.,{closed_flag},.F.,({}),({}),.UNSPECIFIED.);",
            cp_list.join(","),
            mult_list.join(","),
            knot_list.join(","),
        );
        id
    }

    pub(crate) fn edge_curve(&mut self, vp_start: usize, vp_end: usize, curve_id: usize) -> usize {
        let id = self.alloc();
        let _ = writeln!(
            self.out,
            "#{id}=EDGE_CURVE('',#{vp_start},#{vp_end},#{curve_id},.T.);"
        );
        id
    }

    pub(crate) fn oriented_edge(&mut self, ec_id: usize, same_sense: bool) -> usize {
        let id = self.alloc();
        let ss = if same_sense { ".T." } else { ".F." };
        let _ = writeln!(self.out, "#{id}=ORIENTED_EDGE('',*,*,#{ec_id},{ss});");
        id
    }

    pub(crate) fn edge_loop(&mut self, oe_ids: &[usize]) -> usize {
        let id = self.alloc();
        let list: Vec<String> = oe_ids.iter().map(|e| format!("#{e}")).collect();
        let _ = writeln!(self.out, "#{id}=EDGE_LOOP('',({}));", list.join(","));
        id
    }

    pub(crate) fn vertex_loop(&mut self, vp_id: usize) -> usize {
        let id = self.alloc();
        let _ = writeln!(self.out, "#{id}=VERTEX_LOOP('',#{vp_id});");
        id
    }

    pub(crate) fn face_bound(&mut self, loop_id: usize, outer: bool) -> usize {
        let id = self.alloc();
        let kw = if outer {
            "FACE_OUTER_BOUND"
        } else {
            "FACE_BOUND"
        };
        let _ = writeln!(self.out, "#{id}={kw}('',#{loop_id},.T.);");
        id
    }

    pub(crate) fn advanced_face(
        &mut self,
        bound_ids: &[usize],
        surf_id: usize,
        same_sense: bool,
    ) -> usize {
        let id = self.alloc();
        let list: Vec<String> = bound_ids.iter().map(|b| format!("#{b}")).collect();
        let ss = if same_sense { ".T." } else { ".F." };
        let _ = writeln!(
            self.out,
            "#{id}=ADVANCED_FACE('',({}),#{surf_id},{ss});",
            list.join(",")
        );
        id
    }
}

#[inline]
fn clean_zero(x: f64) -> f64 {
    if x.abs() < 1e-13 {
        0.0
    } else {
        x
    }
}

pub(crate) fn step_escape_str(s: &str) -> String {
    s.chars()
        .map(|c| if c == '\'' || c.is_control() { '_' } else { c })
        .collect()
}
