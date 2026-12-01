//! Fase 3 — Adapter bridging `RigFilmSpec` -> `aetheria_motion::UniversalMotionDoc`
//! so `aetheria-rig` operates as a clean domain adapter of the independent Universal Motion Runtime.

use crate::schema::RigFilmSpec;
use aetheria_motion::{
    AttachmentSpec, TransformSpec, UniversalAction, UniversalActor, UniversalCamera,
    UniversalDomain, UniversalMotionDoc, UniversalObject, UniversalTimelineItem,
    CURRENT_SCHEMA_VERSION, UNIVERSAL_MOTION_SCHEMA,
};
use std::collections::HashMap;

/// Converts a `RigFilmSpec` into a validated `aetheria_motion::UniversalMotionDoc`
/// without mutating or coupling `aetheria-motion` to `aetheria-rig`.
pub fn rig_film_to_universal_motion(spec: &RigFilmSpec) -> Result<UniversalMotionDoc, String> {
    let duration = spec.duration_sec().max(0.1);
    let actors: Vec<UniversalActor> = spec
        .actors
        .iter()
        .map(|a| UniversalActor {
            id: a.id.clone(),
            domain: UniversalDomain::Rig,
            preset: Some(a.preset.clone()),
            transform: TransformSpec {
                pos: Some(a.start_pos),
                rot_euler_deg: Some([0.0, a.start_yaw, 0.0]),
                rot_quat: None,
                scale: Some([a.scale, a.scale, a.scale]),
            },
            metadata: HashMap::new(),
        })
        .collect();

    let objects: Vec<UniversalObject> = spec
        .stage
        .props
        .iter()
        .map(|p| UniversalObject {
            id: p.id.clone(),
            domain: UniversalDomain::Object,
            kind: p.kind.clone(),
            transform: TransformSpec {
                pos: Some(p.pos),
                rot_euler_deg: Some([0.0, p.yaw, 0.0]),
                rot_quat: None,
                scale: Some([p.scale, p.scale, p.scale]),
            },
            anchors: HashMap::new(),
            attach: p.attach_to.as_ref().map(|att| AttachmentSpec {
                parent_id: att.actor.clone(),
                anchor: Some(att.bone.clone()),
                offset: att.offset,
                from_t: att.from_t,
                to_t: att.to_t,
            }),
            effects: Vec::new(),
            metadata: HashMap::new(),
        })
        .collect();

    let cameras: Vec<UniversalCamera> = spec
        .camera
        .iter()
        .enumerate()
        .map(|(i, c)| UniversalCamera {
            id: format!("cam_{i}"),
            mode: c.mode.clone(),
            target: c.target.clone(),
            transform: TransformSpec {
                pos: c.eye_pos,
                ..Default::default()
            },
            fov: c.fov.unwrap_or(36.0),
        })
        .collect();

    let timeline: Vec<UniversalTimelineItem> = spec
        .timeline
        .iter()
        .enumerate()
        .map(|(i, b)| UniversalTimelineItem {
            id: format!("beat_{i}"),
            t: b.t,
            target_id: b.actor.clone(),
            domain: UniversalDomain::Rig,
            action: Some(UniversalAction {
                name: b.base.clone(),
                target: None,
                params: HashMap::new(),
            }),
            transform: b.move_to.map(|p| TransformSpec {
                pos: Some(p),
                ..Default::default()
            }),
            path_points: b.path_points.clone().unwrap_or_default(),
            ease: b.ease.clone(),
            weight: 1.0,
            effects: Vec::new(),
        })
        .collect();

    let doc = UniversalMotionDoc {
        schema: UNIVERSAL_MOTION_SCHEMA.to_string(),
        schema_version: CURRENT_SCHEMA_VERSION,
        duration,
        fps: spec.fps.clamp(1, 120),
        actors,
        objects,
        cameras,
        timeline,
        channels: Vec::new(),
    };
    aetheria_motion::validate_universal_motion_doc(&doc)?;
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;
    use aetheria_motion::UniversalMotionRuntime;

    #[test]
    fn demo_rig_film_adapts_cleanly_into_universal_motion_runtime() {
        let spec = crate::demo_12s_film_spec();
        let doc = rig_film_to_universal_motion(&spec).expect("adapt rig film");
        let rt = UniversalMotionRuntime::with_builtin_evaluators();
        let snap = rt.evaluate_frame(&doc, 1.0).expect("evaluate adapted frame");
        assert!(snap.domains[&UniversalDomain::Rig].entities.contains_key("kribo"));
    }
}
