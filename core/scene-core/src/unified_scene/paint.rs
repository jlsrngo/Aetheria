//! K-MAT6: `UnifiedScene` texture-paint sessions wiring
//! `material::PaintCanvas` 3D strokes into the scene (previously isolated),
//! with per-entity dirty tracking for incremental GPU texture upload.

use super::prelude::*;
use super::types::{PaintSession, UnifiedScene};

impl UnifiedScene {
    /// Seeds (or replaces) the paint session canvas for an entity.
    pub fn seed_paint_session(
        &mut self,
        entity_id: &str,
        canvas: material::PaintCanvas,
    ) -> Result<(), String> {
        let ent = self
            .entities
            .get(entity_id)
            .ok_or_else(|| format!("[CHECK] paint: unknown entity '{entity_id}'"))?;
        let rev = ent.mesh_revision;
        self.paint_sessions.insert(
            entity_id.to_string(),
            PaintSession { canvas, mesh_revision: rev, dirty: true },
        );
        Ok(())
    }

    pub fn paint_session(&self, entity_id: &str) -> Option<&PaintSession> {
        self.paint_sessions.get(entity_id)
    }

    pub fn paint_dirty(&self, entity_id: &str) -> bool {
        self.paint_sessions.get(entity_id).map(|s| s.dirty).unwrap_or(false)
    }

    /// Takes the session canvas out for GPU texture upload / inspection,
    /// clearing the dirty flag (the canvas is cloned back into the session
    /// only when the caller re-seeds; use `paint_session` for read access).
    pub fn take_paint_canvas(&mut self, entity_id: &str) -> Option<material::PaintCanvas> {
        let s = self.paint_sessions.get_mut(entity_id)?;
        s.dirty = false;
        Some(s.canvas.clone())
    }

    /// Applies a 3D brush stroke (points + normals, world space) to the
    /// entity's paint session, creating a blank 512x512 session when absent.
    /// Returns the number of texels covered by the stroke bounding pass.
    #[allow(clippy::too_many_arguments)]
    pub fn paint_stroke_3d(
        &mut self,
        entity_id: &str,
        stroke_points: &[(Vec3, Vec3)],
        stamp: &material::BrushStamp,
        stroke_cfg: &material::StrokeConfig,
        symmetry: &material::Symmetry,
    ) -> Result<usize, String> {
        let ent = self
            .entities
            .get(entity_id)
            .ok_or_else(|| format!("[CHECK] paint: unknown entity '{entity_id}'"))?
            .clone();
        if stroke_points.is_empty() {
            return Err("[CHECK] paint: empty stroke".into());
        }
        let mut poly = (*self.effective_poly_part(entity_id)?).clone();
        // Mirror the export path: entities without UVs get an LSCM unwrap so
        // 3D paint has a canvas to land on.
        if poly.faces.iter().any(|f| f.uvs.len() != f.verts.len()) {
            geometry::core::uv::unwrap_lscm(&mut poly, 66.0, 0.001)
                .map_err(|e| format!("[CHECK] paint: auto-unwrap failed: {e}"))?;
        }
        let w = 512u32;
        let h = 512u32;
        let needs_seed = self
            .paint_sessions
            .get(entity_id)
            .map(|s| s.mesh_revision != ent.mesh_revision)
            .unwrap_or(true);
        if needs_seed {
            // Coverage mask from the mesh UVs (gutter for commit dilation).
            // `blank` marks everything covered; commit-time DilationMap in
            // material handles gutters from stored covered flags when the
            // caller seeds a masked canvas via `seed_paint_session`.
            let canvas = material::PaintCanvas::blank(w, h, [1.0, 1.0, 1.0], 0.5);
            self.paint_sessions.insert(
                entity_id.to_string(),
                PaintSession { canvas, mesh_revision: ent.mesh_revision, dirty: false },
            );
        }
        let bvh = geometry::core::bvh::MeshBvh::build(&poly);
        let gbuf = geometry::core::uv_gbuffer::UvGBuffer::build(&poly, None, w, h)
            .map_err(|e| format!("[CHECK] paint: entity '{entity_id}' UVs unusable: {e}"))?;
        let session = self
            .paint_sessions
            .get_mut(entity_id)
            .ok_or_else(|| "[CHECK] paint: session vanished".to_string())?;
        let before: Vec<[f32; 3]> = session.canvas.albedo_linear.clone();
        let geo_points: Vec<(geometry::core::math::Vec3, geometry::core::math::Vec3)> =
            stroke_points
                .iter()
                .map(|&(p, n)| {
                    (
                        geometry::core::math::Vec3::new(p.x as f64, p.y as f64, p.z as f64),
                        geometry::core::math::Vec3::new(n.x as f64, n.y as f64, n.z as f64),
                    )
                })
                .collect();
        material::rasterize_3d_stroke_advanced(
            &mut session.canvas,
            &poly,
            &bvh,
            &gbuf,
            &geo_points,
            stamp,
            stroke_cfg,
            symmetry,
            None,
            None,
            None,
        );
        // K-MAT6 on-the-fly seam bleed (Blender 2..8 px; use 4).
        material::bleed_seams(&mut session.canvas, 4);
        let changed = before
            .iter()
            .zip(session.canvas.albedo_linear.iter())
            .filter(|(a, b)| (a[0] - b[0]).abs() > 1e-6 || (a[1] - b[1]).abs() > 1e-6 || (a[2] - b[2]).abs() > 1e-6)
            .count();
        session.dirty = changed > 0;
        self.depsgraph.mark_pose_dirty();
        Ok(changed)
    }

    /// Commits the entity paint session onto baked material maps.
    pub fn commit_entity_paint(
        &mut self,
        entity_id: &str,
        maps: &mut material::BakedMaterialMaps,
    ) -> Result<bool, String> {
        let session = self
            .paint_sessions
            .get_mut(entity_id)
            .ok_or_else(|| format!("[CHECK] paint: no session for '{entity_id}'"))?;
        if !session.dirty {
            return Ok(false);
        }
        material::commit_paint_onto_maps(&session.canvas.clone(), maps);
        session.dirty = false;
        Ok(true)
    }
}
