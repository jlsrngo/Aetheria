//! Persistent PBVH-style sculpt session (`geometry::core::shaping::deform::sculpt_session`,
//! kernel parity §9).
//!
//! Keeps persistent spatial grid, vertex-to-face adjacency, cached per-face
//! weighted normals, and optional neighbor adjacency across consecutive brush
//! dabs and strokes. Each localized dab touches only vertices inside the brush
//! sphere and updates grid cells and vertex normals only on the 1-ring of moved
//! vertices — eliminating the whole-mesh clone, full normal pass, and
//! signed-volume scan on every dab.

use super::sculpt::{
    cloth_fold_solve, compute_cavity_weight, compute_topology_automask_set,
    compute_view_normal_weight, deform_sculpt_ex, sculpt_adjacency, SculptMode, SculptParams,
};
#[cfg(test)]
use super::sculpt::compute_area_weighted_vertex_normals;
use crate::core::math::Vec3;
use crate::core::mesh::PolyMesh;
use std::collections::{BTreeSet, HashMap};

#[inline]
fn cell_coord(p: Vec3, inv_cell: f64) -> (i32, i32, i32) {
    (
        (p.x * inv_cell).floor().clamp(-1e8, 1e8) as i32,
        (p.y * inv_cell).floor().clamp(-1e8, 1e8) as i32,
        (p.z * inv_cell).floor().clamp(-1e8, 1e8) as i32,
    )
}

#[inline]
fn face_weighted_normal(mesh: &PolyMesh, fi: usize) -> Vec3 {
    let n = mesh.face_normal(fi);
    let a = mesh.face_area(fi).max(1e-12);
    n * a
}

/// Persistent sculpt session amortizing spatial lookup, adjacency, and
/// normal updates across multi-dab sculpting on large meshes (`>= 500k` tris).
#[derive(Debug, Clone)]
pub struct SculptSession {
    mesh: PolyMesh,
    normals: Vec<Vec3>,
    face_wn: Vec<Vec3>,
    vert_faces: Vec<Vec<usize>>,
    adjacency: Option<Vec<Vec<usize>>>,
    cell_size: f64,
    inv_cell: f64,
    grid: HashMap<(i32, i32, i32), Vec<usize>>,
    vert_cell: Vec<(i32, i32, i32)>,
    rest_verts: Vec<Vec3>,
    rest_normals: Vec<Vec3>,
}

/// Localized-path predicate shared by `apply_dab`/`apply_dab_delta` (audit B4):
/// modes whose effect stays inside the brush query sphere.
fn dab_is_localized(mode: SculptMode, params: &SculptParams<'_>) -> bool {
    params.restrict_seed.is_none()
        && matches!(
            mode,
            SculptMode::Inflate
                | SculptMode::Grab
                | SculptMode::Pinch
                | SculptMode::Flatten
                | SculptMode::Crease
                | SculptMode::ClayStrips
                | SculptMode::Layer
                | SculptMode::ClothFold
                | SculptMode::MultiplaneScrape
                | SculptMode::SnakeHook
                | SculptMode::Thumb
                | SculptMode::Pose
                | SculptMode::SlideRelax
                | SculptMode::DrawSharp
                | SculptMode::Rotate
                | SculptMode::Fill
                | SculptMode::Draw
                | SculptMode::Nudge
                | SculptMode::Clay
                | SculptMode::ClayThumb
                | SculptMode::TopologyRake
                | SculptMode::DrawVectorDisplacement
                | SculptMode::EnhanceDetails
                | SculptMode::MultiresDisplacementEraser
                | SculptMode::MultiresDisplacementSmear
                | SculptMode::SceneProject
                | SculptMode::SurfaceSmooth
                | SculptMode::TopologySlide
        )
}

fn dab_query_radius(mode: SculptMode, radius: f64) -> f64 {
    if mode == SculptMode::SnakeHook {
        radius * 1.5
    } else {
        radius
    }
}

/// Count vertices that moved between two snapshots, comparing index-wise
/// over the common prefix and counting every added/removed vertex from a
/// length change as moved. Wholesale topology-changing dabs change the
/// vertex count, where a plain zip silently under-reports (audit residual).
fn count_moved_verts(old: &[Vec3], new: &[Vec3]) -> usize {
    let common = old.len().min(new.len());
    let moved_common = new[..common]
        .iter()
        .zip(&old[..common])
        .filter(|(a, b)| (**a - **b).len_sq() > 1e-24)
        .count();
    moved_common + old.len().abs_diff(new.len())
}

impl SculptSession {
    /// Creates a new persistent sculpt session for `mesh` with spatial grid
    /// cell size `cell_size` (auto-derived from bounds when non-positive/non-finite).
    pub fn new(mesh: PolyMesh, cell_size: f64) -> Self {
        let auto_cell = (mesh.aabb().size().len() / 32.0).max(1e-3);
        let cell_size = if cell_size.is_finite() && cell_size > 1e-6 {
            cell_size
        } else {
            auto_cell
        };
        let inv_cell = 1.0 / cell_size;
        let nv = mesh.verts.len();
        let nf = mesh.faces.len();

        let mut vert_faces = vec![Vec::new(); nv];
        let mut face_wn = Vec::with_capacity(nf);
        let mut raw_normals = vec![Vec3::ZERO; nv];
        for fi in 0..nf {
            let wn = face_weighted_normal(&mesh, fi);
            face_wn.push(wn);
            for &vi in &mesh.faces[fi].verts {
                if vi < nv {
                    vert_faces[vi].push(fi);
                    raw_normals[vi] += wn;
                }
            }
        }
        let normals: Vec<Vec3> = raw_normals.into_iter().map(|n| n.normalized()).collect();
        let rest_verts = mesh.verts.clone();
        let rest_normals = normals.clone();

        let mut grid: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::new();
        let mut vert_cell = Vec::with_capacity(nv);
        for (vi, &p) in mesh.verts.iter().enumerate() {
            let key = if p.is_finite() {
                cell_coord(p, inv_cell)
            } else {
                (0, 0, 0)
            };
            vert_cell.push(key);
            grid.entry(key).or_default().push(vi);
        }

        Self {
            mesh,
            normals,
            face_wn,
            vert_faces,
            adjacency: None,
            cell_size,
            inv_cell,
            grid,
            vert_cell,
            rest_verts,
            rest_normals,
        }
    }

    /// Snapshots the current mesh & normals as the persistent rest base used by
    /// `Layer` and `Clay` height clamping on subsequent dabs/strokes.
    pub fn reset_rest_base(&mut self) {
        self.rest_verts = self.mesh.verts.clone();
        self.rest_normals = self.normals.clone();
    }

    pub fn mesh(&self) -> &PolyMesh {
        &self.mesh
    }

    pub fn normals(&self) -> &[Vec3] {
        &self.normals
    }

    /// Consumes the session and runs one final outward-winding check before
    /// returning the sculpted [`PolyMesh`].
    pub fn into_mesh(mut self) -> PolyMesh {
        self.mesh.ensure_outward_winding();
        self.mesh
    }

    /// Queries all vertex indices strictly within `radius` of `center` using
    /// the persistent spatial hash grid.
    pub fn query_sphere(&self, center: Vec3, radius: f64) -> Vec<usize> {
        if !center.is_finite() || !radius.is_finite() || !(radius > 0.0) {
            return Vec::new();
        }
        let r_cells = (radius * self.inv_cell).ceil() as i32 + 1;
        // Guard against absurdly large queries (e.g. radius >> bounds) by
        // scanning linearly when the cell box would touch more blocks than verts.
        let side = (2 * r_cells as i64 + 1).max(1);
        let box_cells = side.saturating_mul(side).saturating_mul(side);
        if box_cells > (self.grid.len() as i64).saturating_mul(2).max(4096) {
            let r_sq = radius * radius;
            return (0..self.mesh.verts.len())
                .filter(|&i| (self.mesh.verts[i] - center).len_sq() < r_sq)
                .collect();
        }
        let (cx, cy, cz) = cell_coord(center, self.inv_cell);
        let r_sq = radius * radius;
        let mut out = Vec::new();
        for ix in (cx - r_cells)..=(cx + r_cells) {
            for iy in (cy - r_cells)..=(cy + r_cells) {
                for iz in (cz - r_cells)..=(cz + r_cells) {
                    if let Some(bucket) = self.grid.get(&(ix, iy, iz)) {
                        for &vi in bucket {
                            if (self.mesh.verts[vi] - center).len_sq() < r_sq {
                                out.push(vi);
                            }
                        }
                    }
                }
            }
        }
        out.sort_unstable();
        out
    }

    fn ensure_adjacency(&mut self) -> &[Vec<usize>] {
        if self.adjacency.is_none() {
            self.adjacency = Some(sculpt_adjacency(&self.mesh));
        }
        self.adjacency.as_deref().unwrap_or(&[])
    }

    fn avg_normal_over(&self, indices: &[usize], center: Vec3, radius: f64, falloff: super::sculpt::SculptFalloff) -> Vec3 {
        let mut sum = Vec3::ZERO;
        for &i in indices {
            let d = (self.mesh.verts[i] - center).len();
            if d < radius {
                sum += self.normals[i] * falloff.evaluate(d, radius);
            }
        }
        if sum.len_sq() > 1e-12 {
            sum.normalized()
        } else {
            Vec3::Z
        }
    }

    /// Rebuilds incremental state after a whole-mesh fallback edit.
    fn rebuild_caches(&mut self) {
        let cell_size = self.cell_size;
        let mesh = std::mem::take(&mut self.mesh);
        *self = Self::new(mesh, cell_size);
    }

    /// Updates spatial hash cells and 1-ring vertex normals only for `moved` vertices.
    fn commit_moved_vertices(&mut self, moved: &[(usize, Vec3)]) {
        if moved.is_empty() {
            return;
        }
        if moved.len() * 8 >= self.mesh.verts.len() {
            let mut face_mark = vec![false; self.mesh.faces.len()];
            let mut vert_mark = vec![false; self.mesh.verts.len()];
            for &(vi, new_pos) in moved {
                self.mesh.verts[vi] = new_pos;
                if new_pos.is_finite() {
                    let new_key = cell_coord(new_pos, self.inv_cell);
                    let old_key = self.vert_cell[vi];
                    if new_key != old_key {
                        if let Some(bucket) = self.grid.get_mut(&old_key) {
                            if let Some(pos) = bucket.iter().position(|&x| x == vi) {
                                bucket.swap_remove(pos);
                            }
                        }
                        self.grid.entry(new_key).or_default().push(vi);
                        self.vert_cell[vi] = new_key;
                    }
                }
                for &fi in &self.vert_faces[vi] {
                    face_mark[fi] = true;
                }
            }
            for (fi, &dirty) in face_mark.iter().enumerate() {
                if dirty {
                    self.face_wn[fi] = face_weighted_normal(&self.mesh, fi);
                    for &vi in &self.mesh.faces[fi].verts {
                        vert_mark[vi] = true;
                    }
                }
            }
            for (vi, &dirty) in vert_mark.iter().enumerate() {
                if dirty {
                    let mut sum = Vec3::ZERO;
                    for &fi in &self.vert_faces[vi] {
                        sum += self.face_wn[fi];
                    }
                    self.normals[vi] = sum.normalized();
                }
            }
            return;
        }
        let mut touched_faces = BTreeSet::new();
        for &(vi, new_pos) in moved {
            self.mesh.verts[vi] = new_pos;
            if new_pos.is_finite() {
                let new_key = cell_coord(new_pos, self.inv_cell);
                let old_key = self.vert_cell[vi];
                if new_key != old_key {
                    if let Some(bucket) = self.grid.get_mut(&old_key) {
                        if let Some(pos) = bucket.iter().position(|&x| x == vi) {
                            bucket.swap_remove(pos);
                        }
                    }
                    self.grid.entry(new_key).or_default().push(vi);
                    self.vert_cell[vi] = new_key;
                }
            }
            for &fi in &self.vert_faces[vi] {
                touched_faces.insert(fi);
            }
        }
        let mut touched_verts = BTreeSet::new();
        for &fi in &touched_faces {
            self.face_wn[fi] = face_weighted_normal(&self.mesh, fi);
            for &vi in &self.mesh.faces[fi].verts {
                touched_verts.insert(vi);
            }
        }
        for vi in touched_verts {
            let mut sum = Vec3::ZERO;
            for &fi in &self.vert_faces[vi] {
                sum += self.face_wn[fi];
            }
            self.normals[vi] = sum.normalized();
        }
    }

    /// Audit B4: like [`SculptSession::apply_dab`], but for localized modes
    /// also returns the exact vertex-position delta `(index, new_pos)` so
    /// callers holding a second copy of the mesh can update it in place
    /// instead of cloning the whole `PolyMesh` per dab. Returns `None`
    /// for wholesale (non-localized) modes, where topology/colors may
    /// change and the caller must take the full mesh.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_dab_delta(
        &mut self,
        mode: SculptMode,
        center: Vec3,
        radius: f64,
        strength: f64,
        dir: Vec3,
        params: SculptParams<'_>,
        op_id: u32,
    ) -> Result<(usize, Option<Vec<(usize, Vec3)>>), String> {
        if !dab_is_localized(mode, &params) {
            let moved = self.apply_dab(mode, center, radius, strength, dir, params, op_id)?;
            return Ok((moved, None));
        }
        let affected = self.query_sphere(center, dab_query_radius(mode, radius));
        let before: Vec<Vec3> = affected.iter().map(|&i| self.mesh.verts[i]).collect();
        let moved = self.apply_dab(mode, center, radius, strength, dir, params, op_id)?;
        let delta: Vec<(usize, Vec3)> = affected
            .iter()
            .zip(&before)
            .filter_map(|(&i, old)| {
                let new = self.mesh.verts[i];
                if new != *old {
                    Some((i, new))
                } else {
                    None
                }
            })
            .collect();
        Ok((moved, Some(delta)))
    }

    /// Applies one sculpt dab in-place. Returns the number of displaced vertices.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_dab(
        &mut self,
        mode: SculptMode,
        center: Vec3,
        radius: f64,
        strength: f64,
        dir: Vec3,
        params: SculptParams<'_>,
        op_id: u32,
    ) -> Result<usize, String> {
        if self.mesh.faces.is_empty() || self.mesh.verts.is_empty() {
            return Err("[CHECK] sculpt session: empty mesh".into());
        }
        if !radius.is_finite() || radius <= 1e-6 {
            return Err(format!(
                "[CHECK] sculpt session: radius must be finite and > 0 (got {radius})"
            ));
        }
        if !strength.is_finite() {
            return Err(format!(
                "[CHECK] sculpt session: strength must be finite (got {strength})"
            ));
        }
        if !params.cavity_automask.is_finite() || !params.view_normal_automask.is_finite() {
            return Err("[CHECK] sculpt automask factor must be finite".into());
        }
        if let Some(mask) = params.mask {
            if mask.len() != self.mesh.verts.len() {
                return Err(format!(
                    "[CHECK] sculpt mask has {} entries but mesh has {} vertices",
                    mask.len(),
                    self.mesh.verts.len()
                ));
            }
            if mask.iter().any(|m| !m.is_finite()) {
                return Err("[CHECK] sculpt mask entries must be finite".into());
            }
        }
        // Audit BD-N4: Layer/Clay index rest arrays directly; validate
        // their lengths here (stateless path already does) instead of
        // panicking on a short caller-supplied slice.
        if let Some(rv) = params.rest_verts {
            if rv.len() != self.mesh.verts.len() {
                return Err(format!(
                    "[CHECK] sculpt rest_verts has {} entries but mesh has {} vertices",
                    rv.len(),
                    self.mesh.verts.len()
                ));
            }
        }
        if let Some(rn) = params.rest_normals {
            if rn.len() != self.mesh.verts.len() {
                return Err(format!(
                    "[CHECK] sculpt rest_normals has {} entries but mesh has {} vertices",
                    rn.len(),
                    self.mesh.verts.len()
                ));
            }
        }

        // Delegate non-localized / topological / face-set restricted modes cleanly.
        let use_localized = dab_is_localized(mode, &params);
        if !use_localized {
            let next = deform_sculpt_ex(
                &self.mesh,
                mode,
                center,
                radius,
                strength,
                dir,
                0,
                params,
                op_id,
            )?;
            let moved_count = count_moved_verts(&self.mesh.verts, &next.verts);
            self.mesh = next;
            self.rebuild_caches();
            return Ok(moved_count);
        }

        let query_radius = dab_query_radius(mode, radius);
        let affected = self.query_sphere(center, query_radius);
        if affected.is_empty() {
            return Ok(0);
        }

        let needs_adj = params.cavity_automask > 0.0
            || params.topology_automask
            || matches!(
                mode,
                SculptMode::SlideRelax
                    | SculptMode::TopologyRake
                    | SculptMode::EnhanceDetails
                    | SculptMode::MultiresDisplacementEraser
                    | SculptMode::MultiresDisplacementSmear
                    | SculptMode::SurfaceSmooth
                    | SculptMode::TopologySlide
            );
        if needs_adj {
            self.ensure_adjacency();
        }

        let falloff = params.falloff;
        let mut updates: Vec<(usize, Vec3)> = Vec::with_capacity(affected.len());

        match mode {
            SculptMode::Inflate => {
                for &i in &affected {
                    let v = self.mesh.verts[i];
                    let d = (v - center).len();
                    if d < radius {
                        updates.push((i, self.normals[i] * (strength * falloff.evaluate(d, radius))));
                    }
                }
            }
            SculptMode::Grab => {
                let delta = if dir.len_sq() > 1e-12 { dir } else { Vec3::Z };
                for &i in &affected {
                    let v = self.mesh.verts[i];
                    let d = (v - center).len();
                    if d < radius {
                        updates.push((i, delta * (strength * falloff.evaluate(d, radius))));
                    }
                }
            }
            SculptMode::Pinch => {
                let s = strength.clamp(-0.95, 0.95);
                for &i in &affected {
                    let v = self.mesh.verts[i];
                    let d = (v - center).len();
                    if d < radius {
                        updates.push((i, (center - v) * (s * falloff.evaluate(d, radius))));
                    }
                }
            }
            SculptMode::Flatten => {
                let plane_n = if dir.len_sq() > 1e-12 {
                    dir.normalized()
                } else {
                    self.avg_normal_over(&affected, center, radius, falloff)
                };
                let s = strength.clamp(0.0, 1.0);
                for &i in &affected {
                    let v = self.mesh.verts[i];
                    let d = (v - center).len();
                    if d < radius {
                        let w = falloff.evaluate(d, radius);
                        let signed = (v - center).dot(plane_n);
                        updates.push((i, -plane_n * (signed * s * w)));
                    }
                }
            }
            SculptMode::Crease => {
                for &i in &affected {
                    let v = self.mesh.verts[i];
                    let d = (v - center).len();
                    if d < radius {
                        let w = falloff.evaluate(d, radius);
                        let pinch = (center - v) * (0.40 * strength.abs().min(0.85) * w);
                        let indent = self.normals[i] * (-strength * w);
                        updates.push((i, pinch + indent));
                    }
                }
            }
            SculptMode::ClayStrips => {
                let plane_n = self.avg_normal_over(&affected, center, radius, falloff);
                for &i in &affected {
                    let v = self.mesh.verts[i];
                    let d = (v - center).len();
                    if d < radius {
                        let w = falloff.evaluate(d, radius);
                        let cur_h = (v - center).dot(plane_n);
                        let delta = (strength - cur_h) * (0.65 * w);
                        updates.push((i, plane_n * delta));
                    }
                }
            }
            SculptMode::Layer => {
                let max_h = strength.abs();
                let rv = params.rest_verts.unwrap_or(&self.rest_verts);
                let rn = params.rest_normals.unwrap_or(&self.rest_normals);
                for &i in &affected {
                    let v = self.mesh.verts[i];
                    let ref_p = rv[i];
                    let d = (ref_p - center).len();
                    if d < radius {
                        let w = falloff.evaluate(d, radius);
                        let target_h = (strength * w).clamp(-max_h, max_h);
                        let n_use = rn[i];
                        let cur_h = (v - ref_p).dot(n_use);
                        let next_h = if strength >= 0.0 {
                            cur_h.max(target_h)
                        } else {
                            cur_h.min(target_h)
                        };
                        let target = ref_p + n_use * next_h;
                        updates.push((i, target - v));
                    }
                }
            }
            SculptMode::ClothFold => {
                // Shared local XPBD solve with the stateless brush
                // (`cloth_fold_solve`): pleat anchors + structural
                // distance projection, verts outside the brush pinned.
                let mut in_aff = vec![false; self.mesh.verts.len()];
                for &i in &affected {
                    in_aff[i] = true;
                }
                let solved = cloth_fold_solve(
                    &self.mesh, &self.normals, &in_aff, center, radius, strength, dir, falloff,
                );
                for &i in &affected {
                    updates.push((i, solved[i] - self.mesh.verts[i]));
                }
            }
            SculptMode::MultiplaneScrape => {
                let base_n = self.avg_normal_over(&affected, center, radius, falloff);
                let axis = if dir.len_sq() > 1e-12 {
                    let proj = dir - base_n * dir.dot(base_n);
                    if proj.len_sq() > 1e-10 { proj.normalized() } else { Vec3::X }
                } else if base_n.z.abs() < 0.9 {
                    base_n.cross(Vec3::Z).normalized()
                } else {
                    Vec3::X
                };
                let side_dir = base_n.cross(axis).normalized();
                let s = strength.abs().clamp(0.0, 1.0);
                let tilt = if params.scrape_angle_deg > 0.0 {
                    params.scrape_angle_deg.clamp(1.0, 85.0).to_radians().sin()
                } else {
                    0.45
                };
                for &i in &affected {
                    let v = self.mesh.verts[i];
                    let d = (v - center).len();
                    if d < radius {
                        let w = falloff.evaluate(d, radius);
                        let rel = v - center;
                        let plane_n = (base_n + side_dir * (tilt * rel.dot(side_dir).signum())).normalized();
                        let signed = rel.dot(plane_n);
                        if signed > 0.0 {
                            updates.push((i, -plane_n * (signed * s * w)));
                        }
                    }
                }
            }
            SculptMode::SnakeHook => {
                let delta = if dir.len_sq() > 1e-12 { dir } else { Vec3::Z };
                let eff_radius = radius * 1.5;
                for &i in &affected {
                    let v = self.mesh.verts[i];
                    let d = (v - center).len();
                    if d < eff_radius {
                        let u = 1.0 - d / eff_radius;
                        let w = u * u * (3.0 - 2.0 * u);
                        updates.push((i, delta * (strength * w)));
                    }
                }
            }
            SculptMode::Thumb | SculptMode::ClayThumb => {
                let stroke_dir = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::X };
                let avg_n = self.avg_normal_over(&affected, center, radius, falloff);
                let cp = avg_n.cross(stroke_dir);
                let push_dir = if cp.len_sq() > 1e-12 { cp.normalized() } else { Vec3::Y };
                let squared = mode == SculptMode::ClayThumb;
                for &i in &affected {
                    let v = self.mesh.verts[i];
                    let d = (v - center).len();
                    if d < radius {
                        let w = falloff.evaluate(d, radius);
                        let fac = if squared { w * w } else { w };
                        updates.push((i, push_dir * (strength * fac)));
                    }
                }
            }
            SculptMode::Pose => {
                let avg_axis = self.avg_normal_over(&affected, center, radius, falloff);
                let limb = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::X };
                let bend_axis = limb.cross(avg_axis);
                let axis = if bend_axis.len_sq() > 1e-12 { bend_axis.normalized() } else { avg_axis };
                let max_angle = strength.clamp(-1.5, 1.5);
                for &i in &affected {
                    let v = self.mesh.verts[i];
                    let d = (v - center).len();
                    if d < radius {
                        let angle = max_angle * falloff.evaluate(d, radius);
                        let rel = v - center;
                        let (s, c) = angle.sin_cos();
                        let np = center + rel * c + axis.cross(rel) * s + axis * (rel.dot(axis) * (1.0 - c));
                        updates.push((i, np - v));
                    }
                }
            }
            SculptMode::Rotate => {
                let axis = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::Z };
                let max_angle = strength.clamp(-1.5, 1.5);
                for &i in &affected {
                    let v = self.mesh.verts[i];
                    let d = (v - center).len();
                    if d < radius {
                        let angle = max_angle * falloff.evaluate(d, radius);
                        let rel = v - center;
                        let (s, c) = angle.sin_cos();
                        let np = center + rel * c + axis.cross(rel) * s + axis * (rel.dot(axis) * (1.0 - c));
                        updates.push((i, np - v));
                    }
                }
            }
            SculptMode::DrawSharp => {
                let s = strength.clamp(-0.95, 0.95);
                for &i in &affected {
                    let v = self.mesh.verts[i];
                    let d = (v - center).len();
                    if d < radius {
                        let linear_w = 1.0 - d / radius;
                        let pinch = (center - v) * (0.35 * s * linear_w);
                        updates.push((i, self.normals[i] * (s * linear_w) + pinch));
                    }
                }
            }
            SculptMode::Draw => {
                for &i in &affected {
                    let v = self.mesh.verts[i];
                    let d = (v - center).len();
                    if d < radius {
                        let linear_w = 1.0 - d / radius;
                        updates.push((i, self.normals[i] * (strength * linear_w)));
                    }
                }
            }
            SculptMode::DrawVectorDisplacement => {
                let du = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::Z };
                for &i in &affected {
                    let v = self.mesh.verts[i];
                    let d = (v - center).len();
                    if d < radius {
                        updates.push((i, du * (strength * (1.0 - d / radius))));
                    }
                }
            }
            SculptMode::Clay => {
                let rv = params.rest_verts.unwrap_or(&self.rest_verts);
                let rn = params.rest_normals.unwrap_or(&self.rest_normals);
                let cap = strength.abs() * 1.5;
                for &i in &affected {
                    let v = self.mesh.verts[i];
                    let d = (v - center).len();
                    if d < radius {
                        let w = falloff.evaluate(d, radius);
                        let inc = strength * w * w;
                        let cur_h = (v - rv[i]).dot(rn[i]);
                        let next_h = if strength >= 0.0 {
                            (cur_h + inc).min(cap)
                        } else {
                            (cur_h + inc).max(-cap)
                        };
                        let target = rv[i] + rn[i] * next_h;
                        updates.push((i, target - v));
                    }
                }
            }
            SculptMode::Fill => {
                let plane_n = self.avg_normal_over(&affected, center, radius, falloff);
                for &i in &affected {
                    let v = self.mesh.verts[i];
                    let d = (v - center).len();
                    if d < radius {
                        let delta = strength - (v - center).dot(plane_n);
                        if delta > 0.0 {
                            updates.push((i, plane_n * (delta * 0.65 * falloff.evaluate(d, radius))));
                        }
                    }
                }
            }
            SculptMode::Nudge => {
                let stroke = if dir.len_sq() > 1e-12 { dir } else { Vec3::X };
                for &i in &affected {
                    let v = self.mesh.verts[i];
                    let d = (v - center).len();
                    if d < radius {
                        let tangential = stroke - self.normals[i] * stroke.dot(self.normals[i]);
                        updates.push((i, tangential * (strength * falloff.evaluate(d, radius))));
                    }
                }
            }
            SculptMode::SceneProject => {
                let ray_dir = if dir.len_sq() > 1e-12 {
                    dir.normalized()
                } else {
                    self.avg_normal_over(&affected, center, radius, falloff)
                };
                let s = strength.clamp(0.0, 1.0);
                for &i in &affected {
                    let v = self.mesh.verts[i];
                    let d = (v - center).len();
                    if d < radius {
                        let linear_w = 1.0 - d / radius;
                        updates.push((i, -ray_dir * ((v - center).dot(ray_dir) * s * linear_w)));
                    }
                }
            }
            SculptMode::SlideRelax | SculptMode::SurfaceSmooth | SculptMode::EnhanceDetails | SculptMode::MultiresDisplacementEraser | SculptMode::MultiresDisplacementSmear => {
                let adj = self.adjacency.as_deref().unwrap_or(&[]);
                let s = strength.clamp(0.0, 1.0);
                let brush_avg = if mode == SculptMode::SurfaceSmooth {
                    self.avg_normal_over(&affected, center, radius, falloff)
                } else {
                    Vec3::Z
                };
                let stroke = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::X };
                for &i in &affected {
                    let v = self.mesh.verts[i];
                    let d = (v - center).len();
                    if d >= radius || adj[i].is_empty() {
                        continue;
                    }
                    let w = falloff.evaluate(d, radius);
                    let mut avg = Vec3::ZERO;
                    for &ni in &adj[i] {
                        avg += self.mesh.verts[ni];
                    }
                    avg = avg * (1.0 / adj[i].len() as f64);
                    let delta = avg - v;
                    let disp = match mode {
                        SculptMode::SlideRelax => {
                            (delta - self.normals[i] * delta.dot(self.normals[i])) * (s * w)
                        }
                        SculptMode::SurfaceSmooth => {
                            let tan = delta - self.normals[i] * delta.dot(self.normals[i]);
                            let fraw = self.normals[i].dot(brush_avg).clamp(0.0, 1.0);
                            let ft = ((fraw - 0.2) / 0.6).clamp(0.0, 1.0);
                            let facing = ft * ft * (3.0 - 2.0 * ft);
                            tan * (s * w * 0.5 * facing)
                        }
                        SculptMode::EnhanceDetails => (v - avg) * (s * w),
                        SculptMode::MultiresDisplacementEraser => {
                            (self.normals[i] * delta.dot(self.normals[i])) * (s * w)
                        }
                        SculptMode::MultiresDisplacementSmear => {
                            let tan = delta - self.normals[i] * delta.dot(self.normals[i]);
                            let st = stroke - self.normals[i] * stroke.dot(self.normals[i]);
                            (tan + st * 0.25) * (s * w)
                        }
                        _ => Vec3::ZERO,
                    };
                    updates.push((i, disp));
                }
            }
            SculptMode::TopologySlide | SculptMode::TopologyRake => {
                let adj = self.adjacency.as_deref().unwrap_or(&[]);
                let stroke = if dir.len_sq() > 1e-12 { dir.normalized() } else { Vec3::X };
                let s = strength.clamp(0.0, 1.0);
                for &i in &affected {
                    let v = self.mesh.verts[i];
                    let d = (v - center).len();
                    if d >= radius || adj[i].is_empty() {
                        continue;
                    }
                    let w = falloff.evaluate(d, radius);
                    let tangential = stroke - self.normals[i] * stroke.dot(self.normals[i]);
                    let tlen = tangential.len();
                    if tlen <= 1e-12 {
                        continue;
                    }
                    let tdir = tangential * (1.0 / tlen);
                    let mut best: Option<(f64, Vec3)> = None;
                    for &ni in &adj[i] {
                        let edge = self.mesh.verts[ni] - v;
                        let elen = edge.len();
                        if elen <= 1e-12 {
                            continue;
                        }
                        let align = edge.dot(tdir) / elen;
                        if best.is_none_or(|(ba, _)| align > ba) {
                            best = Some((align, edge));
                        }
                    }
                    if let Some((align, edge)) = best {
                        if align > 0.0 {
                            let factor = if mode == SculptMode::TopologyRake {
                                s * w * align.min(1.0)
                            } else {
                                s * w
                            };
                            updates.push((i, edge * factor));
                        }
                    }
                }
            }
            _ => unreachable!(),
        }

        // Apply mask, cavity, view-normal, and topology automask weights cleanly before committing.
        let mut moved: Vec<(usize, Vec3)> = Vec::with_capacity(updates.len());
        let adj_opt = self.adjacency.as_deref();
        let topo_allowed = if params.topology_automask {
            adj_opt.map(|adj| {
                compute_topology_automask_set(&self.mesh.verts, adj, &affected, center)
            })
        } else {
            None
        };
        for (i, mut disp) in updates {
            if let Some(ref allowed) = topo_allowed {
                if !allowed[i] {
                    continue;
                }
            }
            if let Some(mask) = params.mask {
                disp = disp * (1.0 - (mask[i] as f64).clamp(0.0, 1.0));
            }
            if params.cavity_automask > 0.0 {
                if let Some(adj) = adj_opt {
                    let cw = compute_cavity_weight(
                        &self.mesh.verts,
                        &self.normals,
                        adj,
                        i,
                        params.cavity_automask,
                        params.cavity_invert,
                    );
                    disp = disp * cw;
                }
            }
            if params.view_normal.is_some() && params.view_normal_automask > 0.0 {
                disp = disp
                    * compute_view_normal_weight(
                        self.normals[i],
                        params.view_normal,
                        params.view_normal_automask,
                    );
            }
            if disp.len_sq() > 1e-24 {
                moved.push((i, self.mesh.verts[i] + disp));
            }
        }
        let count = moved.len();
        self.commit_moved_vertices(&moved);
        Ok(count)
    }

    /// Applies a continuous brush stroke along `path` at `radius * spacing` intervals.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_stroke(
        &mut self,
        mode: SculptMode,
        path: &[Vec3],
        radius: f64,
        strength: f64,
        dir: Vec3,
        spacing: f64,
        params: SculptParams<'_>,
        op_id: u32,
    ) -> Result<usize, String> {
        if path.is_empty() {
            return Err("[CHECK] sculpt stroke path must not be empty".into());
        }
        if path.iter().any(|p| !p.is_finite()) {
            return Err("[CHECK] sculpt stroke path points must be finite".into());
        }
        if !radius.is_finite() || radius <= 1e-6 {
            return Err(format!(
                "[CHECK] sculpt session: radius must be finite and > 0 (got {radius})"
            ));
        }
        let step = (radius * spacing.clamp(0.05, 1.0)).max(1e-6);
        let mut centers = vec![path[0]];
        let mut carry = 0.0f64;
        for seg in path.windows(2) {
            let (a, b) = (seg[0], seg[1]);
            let len = (b - a).len();
            if len < 1e-15 {
                continue;
            }
            let mut d = step - carry;
            while d < len {
                centers.push(a + (b - a) * (d / len));
                d += step;
            }
            carry = len - (d - step);
        }
        if centers.last() != path.last() {
            centers.push(*path.last().unwrap());
        }
        let mut total_moved = 0usize;
        for c in centers {
            total_moved += self.apply_dab(mode, c, radius, strength, dir, params, op_id)?;
        }
        Ok(total_moved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::primitives::make_sphere;
    use crate::core::shaping::deform::deform_sculpt;

    #[test]
    fn sculpt_session_grab_matches_stateless_exactly() {
        let base = make_sphere(1.0, 128, 64, 1);
        let center = Vec3::new(0.0, 1.0, 0.0);
        let radius = 0.35;
        let dir = Vec3::new(0.0, 2.0, 0.0);
        let strength = 0.5;

        let stateless = deform_sculpt(&base, SculptMode::Grab, center, radius, strength, dir, 0, 1).unwrap();
        let mut sess = SculptSession::new(base, radius);
        let moved = sess
            .apply_dab(
                SculptMode::Grab,
                center,
                radius,
                strength,
                dir,
                SculptParams::default(),
                1,
            )
            .unwrap();
        assert!(moved > 50);
        let out = sess.into_mesh();
        assert_eq!(out.verts.len(), stateless.verts.len());
        for (i, (a, b)) in out.verts.iter().zip(&stateless.verts).enumerate() {
            assert!((*a - *b).len() < 1e-11, "vert {i}: {a:?} vs {b:?}");
        }
    }

    #[test]
    fn sculpt_session_short_rest_slice_errors_not_panics() {
        // Audit BD-N4 regression: short rest_verts must Err, not panic
        // when Layer indexes rv[i].
        let base = make_sphere(1.0, 16, 12, 1);
        let mut sess = SculptSession::new(base, 0.35);
        let short_rest = [Vec3::ZERO; 2];
        let mut params = SculptParams::default();
        params.rest_verts = Some(&short_rest);
        let err = sess
            .apply_dab(
                SculptMode::Layer,
                Vec3::new(0.0, 1.0, 0.0),
                0.35,
                0.5,
                Vec3::Z,
                params,
                1,
            )
            .unwrap_err();
        assert!(err.contains("rest_verts"), "got: {err}");
    }

    #[test]
    fn sculpt_session_incremental_normals_match_recomputed() {
        let base = make_sphere(1.0, 48, 24, 1);
        let mut sess = SculptSession::new(base, 0.25);
        for (c, mode) in [
            (Vec3::new(0.0, 1.0, 0.0), SculptMode::Inflate),
            (Vec3::new(0.3, 0.9, 0.1), SculptMode::Grab),
            (Vec3::new(-0.2, 0.9, -0.2), SculptMode::Smooth),
        ] {
            sess.apply_dab(mode, c, 0.3, 0.25, Vec3::Y, SculptParams::default(), 2)
                .unwrap();
        }
        let recomputed = compute_area_weighted_vertex_normals(sess.mesh());
        for (i, (inc, full)) in sess.normals().iter().zip(&recomputed).enumerate() {
            assert!((*inc - *full).len() < 1e-11, "normal {i} mismatch: {inc:?} vs {full:?}");
        }
    }

    #[test]
    fn sculpt_session_apply_dab_delta_matches_mesh_change() {
        // Audit B4: localized dab delta must reproduce the session mesh
        // exactly when applied to the pre-dab positions; wholesale modes
        // (Mask) must return None so callers take the full-mesh path.
        let base = make_sphere(1.0, 32, 16, 1);
        let mut sess = SculptSession::new(base.clone(), 0.2);
        let before = base.verts.clone();
        let (moved, delta) = sess
            .apply_dab_delta(
                SculptMode::Inflate,
                Vec3::new(0.0, 1.0, 0.0),
                0.35,
                0.2,
                Vec3::Y,
                SculptParams::default(),
                5,
            )
            .unwrap();
        assert!(moved > 0);
        let delta = delta.expect("localized Inflate must return a delta");
        assert!(!delta.is_empty());
        let mut replayed = before.clone();
        for (idx, pos) in &delta {
            assert!((*pos - before[*idx]).len_sq() > 0.0, "delta entries must actually move");
            replayed[*idx] = *pos;
        }
        for (i, (a, b)) in replayed.iter().zip(sess.mesh().verts.iter()).enumerate() {
            assert!((*a - *b).len() < 1e-12, "vert {i}: delta replay {a:?} vs mesh {b:?}");
        }
        // Wholesale mode: no delta (caller clones the full mesh).
        let (_m, wholesale) = sess
            .apply_dab_delta(
                SculptMode::Mask,
                Vec3::new(0.0, 1.0, 0.0),
                0.3,
                0.5,
                Vec3::Y,
                SculptParams::default(),
                6,
            )
            .unwrap();
        assert!(wholesale.is_none(), "Mask is wholesale and must not return a vertex delta");
    }

    #[test]
    fn sculpt_session_stroke_displaces_along_path() {
        let base = make_sphere(1.0, 32, 16, 1);
        let mut sess = SculptSession::new(base.clone(), 0.2);
        let path = [
            Vec3::new(-0.6, 0.8, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.6, 0.8, 0.0),
        ];
        let moved = sess
            .apply_stroke(
                SculptMode::Inflate,
                &path,
                0.3,
                0.1,
                Vec3::Y,
                0.25,
                SculptParams::default(),
                3,
            )
            .unwrap();
        assert!(moved > 0);
        let out = sess.into_mesh();
        let inv = crate::invariants::MeshInvariants::compute(&out);
        assert!(inv.watertight && inv.non_manifold_edges == 0, "{inv:?}");
    }

    #[test]
    fn count_moved_verts_counts_added_and_removed_vertices() {
        // Audit residual: wholesale dab moved-count zipped old/new vertex
        // lists, truncating at the shorter one — topology-changing dabs
        // (Trim/Simplify) silently under-reported moved vertices.
        let v = |x: f64| Vec3::new(x, 0.0, 0.0);
        let old: Vec<Vec3> = (0..5).map(|i| v(i as f64)).collect();
        assert_eq!(count_moved_verts(&old, &old), 0);
        let mut moved_one = old.clone();
        moved_one[2] = v(99.0);
        assert_eq!(count_moved_verts(&old, &moved_one), 1);
        // Two trailing verts removed, prefix untouched: both count.
        assert_eq!(count_moved_verts(&old, &old[..3]), 2);
        // Two verts appended, prefix untouched: both count.
        let mut appended = old.clone();
        appended.push(v(5.0));
        appended.push(v(6.0));
        assert_eq!(count_moved_verts(&old, &appended), 2);
        // One prefix vert moved plus two removed.
        let mut shrunk_moved = old[..3].to_vec();
        shrunk_moved[1] = v(-7.0);
        assert_eq!(count_moved_verts(&old, &shrunk_moved), 3);
    }
}
