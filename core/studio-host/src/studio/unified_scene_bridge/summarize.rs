//! Entity summary projection for build/evaluate/edit responses.
use crate::engine::unified_scene::UnifiedScene;

use super::types::UnifiedEntitySummary;

pub(crate) fn summarize_entities(scene: &UnifiedScene) -> Vec<UnifiedEntitySummary> {
    scene
        .build_order
        .iter()
        .filter_map(|id| scene.entities.get(id))
        .map(|e| {
            let (base_color, metallic, roughness) = scene
                .session
                .get_poly_part(&e.forma_part)
                .ok()
                .and_then(|poly| {
                    poly.faces
                        .first()
                        .and_then(|f| poly.materials.get(f.mat_id as usize))
                        .or_else(|| poly.materials.first())
                        .map(|m| (m.color, m.metallic, m.roughness))
                })
                .unwrap_or(([0.78, 0.78, 0.80, 1.0], 0.05, 0.55));
            UnifiedEntitySummary {
                id: e.id.clone(),
                part_type: e.role.clone(),
                parent: e.parent_id.clone(),
                rig_group: e.rig_group.clone(),
                mesh_revision: e.mesh_revision,
                conditioning_provenance: e.conditioning_provenance.clone(),
                bounds_min: e.bounds.0,
                bounds_max: e.bounds.1,
                has_baked_material: scene.baked_materials.contains_key(&e.id),
                base_color,
                metallic,
                roughness,
            }
        })
        .collect()
}
