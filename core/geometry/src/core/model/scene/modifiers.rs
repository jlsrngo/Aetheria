//! Part modifiers: boolean, extrude/inset/bevel/subsurf/shell, transforms, arrays.
use crate::boolean::{BoolOp, BoolSolver};
use crate::invariants::MeshInvariants;
use crate::math::Vec3;
use crate::ops;
use crate::selector::{EdgeSelector, FaceSelector};
use std::sync::Arc;

use super::types::{Scene, SceneError};

impl Scene {
    pub fn boolean_parts(
        &mut self,
        target: &str,
        other: &str,
        op_kind: BoolOp,
        keep_other: bool,
    ) -> Result<MeshInvariants, SceneError> {
        let a = Arc::clone(self.get_part(target)?);
        let b = Arc::clone(self.get_part(other)?);
        let op = self.next_op();
        let res = crate::boolean::boolean_op(&a, &b, op_kind, Some(other), op)
            .map_err(SceneError::OpFailed)?;
        let inv = self.set_part(target, res)?;
        if !keep_other && target != other {
            self.parts.remove(other);
        }
        Ok(inv)
    }

    /// Boolean with explicit solver selection (GEO-01): `BoolSolver::Exact`
    /// preserves input geometry by construction at high cost; `Auto` is the
    /// default chain used by [`Self::boolean_parts`].
    pub fn boolean_parts_with_solver(
        &mut self,
        target: &str,
        other: &str,
        op_kind: BoolOp,
        keep_other: bool,
        solver: BoolSolver,
    ) -> Result<MeshInvariants, SceneError> {
        let a = Arc::clone(self.get_part(target)?);
        let b = Arc::clone(self.get_part(other)?);
        let op = self.next_op();
        let res = crate::boolean::boolean_op_with_solver(&a, &b, op_kind, Some(other), op, solver, false, false)
            .map_err(SceneError::OpFailed)?;
        let inv = self.set_part(target, res)?;
        if !keep_other && target != other {
            self.parts.remove(other);
        }
        Ok(inv)
    }

    pub fn extrude(
        &mut self,
        target: &str,
        sel: &FaceSelector,
        dist: f64,
        dir: Option<Vec3>,
    ) -> Result<MeshInvariants, SceneError> {
        let m = Arc::clone(self.get_part(target)?);
        let op = self.next_op();
        let res = ops::extrude_faces(&m, sel, dist, dir, op).map_err(SceneError::OpFailed)?;
        self.set_part(target, res)
    }

    pub fn inset(
        &mut self,
        target: &str,
        sel: &FaceSelector,
        amount: f64,
        depth: f64,
    ) -> Result<MeshInvariants, SceneError> {
        let m = Arc::clone(self.get_part(target)?);
        let op = self.next_op();
        let res = ops::inset_faces(&m, sel, amount, depth, op).map_err(SceneError::OpFailed)?;
        self.set_part(target, res)
    }

    pub fn bevel(
        &mut self,
        target: &str,
        sel: &EdgeSelector,
        width: f64,
        segments: usize,
    ) -> Result<MeshInvariants, SceneError> {
        let m = Arc::clone(self.get_part(target)?);
        let op = self.next_op();
        let (res, warn) = ops::bevel_edges_with_warning(&m, sel, width, segments, op)
            .map_err(SceneError::OpFailed)?;
        if let Some(msg) = warn {
            self.push_warning(msg);
        }
        self.set_part(target, res)
    }

    pub fn subsurf(&mut self, target: &str, levels: usize) -> Result<MeshInvariants, SceneError> {
        let m = Arc::clone(self.get_part(target)?);
        let op = self.next_op();
        if levels > 4 {
            self.push_warning(format!(
                "subsurf: levels={levels} clamped to 4 (supported range 0..=4)"
            ));
        }
        let res = ops::subsurf_catmull_clark(&m, levels, op);
        self.set_part(target, res)
    }

    pub fn shell(
        &mut self,
        target: &str,
        thickness: f64,
        open_top: bool,
    ) -> Result<MeshInvariants, SceneError> {
        let m = Arc::clone(self.get_part(target)?);
        let op = self.next_op();
        let res = ops::shell_solid(&m, thickness, open_top, op).map_err(SceneError::OpFailed)?;
        self.set_part(target, res)
    }

    pub fn transform(
        &mut self,
        target: &str,
        translate: Vec3,
        rotate_deg: Vec3,
        scale: Vec3,
    ) -> Result<MeshInvariants, SceneError> {
        if !scale.x.is_finite()
            || !scale.y.is_finite()
            || !scale.z.is_finite()
            || scale.x.abs() <= 1e-9
            || scale.y.abs() <= 1e-9
            || scale.z.abs() <= 1e-9
        {
            return Err(SceneError::OpFailed(format!(
                "scale requires non-zero finite axes (sx={}, sy={}, sz={})",
                scale.x, scale.y, scale.z
            )));
        }
        let mut m = (**self.get_part(target)?).clone();
        if (scale.x - 1.0).abs() > 1e-12
            || (scale.y - 1.0).abs() > 1e-12
            || (scale.z - 1.0).abs() > 1e-12
        {
            m.scale(scale);
        }
        if rotate_deg.len_sq() > 1e-12 {
            m.rotate_deg(rotate_deg.x, rotate_deg.y, rotate_deg.z);
        }
        if translate.len_sq() > 1e-12 {
            m.translate(translate);
        }
        self.set_part(target, m)
    }

    /// Relational placement: place `target` resting on `z = z_val` (min_z aligned).
    pub fn align_bottom_z(
        &mut self,
        target: &str,
        z_val: f64,
    ) -> Result<MeshInvariants, SceneError> {
        let mut m = (**self.get_part(target)?).clone();
        let bb = m.aabb();
        if bb.is_valid() {
            m.translate(Vec3::new(0.0, 0.0, z_val - bb.min.z));
        }
        self.set_part(target, m)
    }

    /// Relational placement: place `target` directly on top of `base` (flush in Z).
    pub fn place_on(&mut self, target: &str, base: &str) -> Result<MeshInvariants, SceneError> {
        let base_bb = self.get_part(base)?.aabb();
        self.align_bottom_z(target, base_bb.max.z)
    }

    pub fn mirror(
        &mut self,
        target: &str,
        axis: char,
        union_with_orig: bool,
    ) -> Result<MeshInvariants, SceneError> {
        let m = Arc::clone(self.get_part(target)?);
        let op = self.next_op();
        let res = ops::mirror_mesh(&m, axis, union_with_orig, op).map_err(SceneError::OpFailed)?;
        self.set_part(target, res)
    }

    pub fn array_linear(
        &mut self,
        target: &str,
        count: usize,
        step: Vec3,
        union_all: bool,
    ) -> Result<MeshInvariants, SceneError> {
        let m = Arc::clone(self.get_part(target)?);
        let op = self.next_op();
        let res =
            ops::array_linear_bounded(&m, count, step, union_all, self.max_faces_per_part, op)
                .map_err(SceneError::OpFailed)?;
        self.set_part(target, res)
    }

    pub fn array_radial(
        &mut self,
        target: &str,
        count: usize,
        union_all: bool,
    ) -> Result<MeshInvariants, SceneError> {
        let m = Arc::clone(self.get_part(target)?);
        let op = self.next_op();
        let res = ops::array_radial_ex_bounded(
            &m,
            count,
            0.0,
            'z',
            union_all,
            self.max_faces_per_part,
            op,
        )
        .map_err(SceneError::OpFailed)?;
        self.set_part(target, res)
    }
}
