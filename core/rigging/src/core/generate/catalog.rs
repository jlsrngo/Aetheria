//! Metarig catalog + feature sets (kernel parity K-RIG19, minimal per
//! owner decision): composable feature builders (spine+head, arm, leg)
//! and four presets (human, quadruped, bird, fish) whose output feeds
//! `generate_rigify`. Layouts are Z-up with forward +Y unless noted.

use crate::core::graph::skeleton::{BoneCollection, RigBone, RigSkeleton};
use glam::Vec3;
use std::collections::BTreeSet;

/// Tags bones into a `rigify_<kind>` collection (generator stage-1 input).
pub fn tag_metarig_bones(skel: &mut RigSkeleton, kind: &str, ids: &[&str]) -> Result<(), String> {
    let coll_name = format!("rigify_{kind}");
    let idx = match skel.collections.iter().position(|c| c.name == coll_name) {
        Some(i) => i,
        None => {
            skel.add_collection(coll_name.clone())?;
            skel.collections.len() - 1
        }
    };
    for id in ids {
        skel.assign_bone_to_collection(id, idx)?;
    }
    Ok(())
}

fn bone(id: &str, parent: Option<&str>, head: Vec3, tail: Vec3) -> RigBone {
    RigBone::new(id, parent.map(|p| p.to_string()), head, tail)
}

/// Feature set: vertical spine chain + head bone (tagged spine/head).
/// `base` is the pelvis position; segments rise along +Z.
pub fn add_spine_head_feature(
    skel: &mut RigSkeleton,
    base: Vec3,
    segment_len: f32,
) -> Result<Vec<String>, String> {
    let names = ["spine", "chest", "neck"];
    let mut prev: Option<String> = None;
    for (i, name) in names.iter().enumerate() {
        let head = base + Vec3::new(0.0, 0.0, i as f32 * segment_len);
        let tail = head + Vec3::new(0.0, 0.0, segment_len);
        skel.add_bone(bone(name, prev.as_deref(), head, tail))?;
        prev = Some(name.to_string());
    }
    let head_base = base + Vec3::new(0.0, 0.0, 3.0 * segment_len);
    skel.add_bone(bone("head", Some("neck"), head_base, head_base + Vec3::new(0.0, 0.0, segment_len * 1.2)))?;
    tag_metarig_bones(skel, "spine", &names)?;
    tag_metarig_bones(skel, "head", &["head"])?;
    Ok(names.iter().map(|s| s.to_string()).collect())
}

/// Feature set: one limb (upper/lower/end) from `root` descending along
/// `dir` (unit-ish, scaled per segment to `seg_lens`), tagged arm/leg.
pub fn add_limb_feature(
    skel: &mut RigSkeleton,
    kind: &str,
    names: &[&str],
    parent: &str,
    root: Vec3,
    dir: Vec3,
    seg_lens: [f32; 3],
) -> Result<Vec<String>, String> {
    let d = dir.normalize_or_zero();
    if d.length_squared() <= 1e-9 {
        return Err("[CHECK] add_limb_feature: direction must be non-zero".into());
    }
    let mut pos = root;
    let mut prev = parent.to_string();
    for (i, name) in names.iter().enumerate() {
        let tail = pos + d * seg_lens[i];
        skel.add_bone(bone(name, Some(&prev), pos, tail))?;
        pos = tail;
        prev = name.to_string();
    }
    tag_metarig_bones(skel, kind, &names.iter().map(|s| *s).collect::<Vec<_>>())?;
    Ok(names.iter().map(|s| s.to_string()).collect())
}

/// Catalog preset names.
pub fn metarig_catalog() -> Vec<&'static str> {
    vec!["human", "quadruped", "bird", "fish"]
}

/// Builds a preset metarig skeleton by name.
pub fn build_metarig(name: &str) -> Result<RigSkeleton, String> {
    match name {
        "human" => build_human(),
        "quadruped" => build_quadruped(),
        "bird" => build_bird(),
        "fish" => build_fish(),
        other => Err(format!(
            "[CHECK] build_metarig: unknown metarig '{other}' (catalog: {})",
            metarig_catalog().join(", ")
        )),
    }
}

fn build_human() -> Result<RigSkeleton, String> {
    let mut skel = RigSkeleton::new();
    add_spine_head_feature(&mut skel, Vec3::new(0.0, 0.0, 0.85), 0.25)?;
    for side in ["L", "R"] {
        let sx = if side == "L" { -1.0 } else { 1.0 };
        let down = Vec3::new(sx * 0.85, 0.0, -0.55).normalize();
        add_limb_feature(
            &mut skel,
            "arm",
            &[
                &format!("upper_arm.{side}"),
                &format!("forearm.{side}"),
                &format!("hand.{side}"),
            ],
            "chest",
            Vec3::new(sx * 0.2, 0.0, 1.45),
            down,
            [0.42, 0.38, 0.18],
        )?;
        add_limb_feature(
            &mut skel,
            "leg",
            &[
                &format!("thigh.{side}"),
                &format!("shin.{side}"),
                &format!("foot.{side}"),
            ],
            "spine",
            Vec3::new(sx * 0.1, 0.0, 0.85),
            Vec3::new(sx * 0.05, 0.0, -1.0),
            [0.42, 0.4, 0.16],
        )?;
    }
    tag_metarig_bones(&mut skel, "super_face", &["head"])?;
    Ok(skel)
}

fn build_quadruped() -> Result<RigSkeleton, String> {
    let mut skel = RigSkeleton::new();
    // Horizontal spine along +Y at z=0.6, head forward.
    skel.add_bone(bone("root", None, Vec3::new(0.0, -0.55, 0.6), Vec3::new(0.0, -0.1, 0.62)))?;
    skel.add_bone(bone("spine", Some("root"), Vec3::new(0.0, -0.1, 0.62), Vec3::new(0.0, 0.35, 0.68)))?;
    skel.add_bone(bone("neck", Some("spine"), Vec3::new(0.0, 0.35, 0.68), Vec3::new(0.0, 0.55, 0.72)))?;
    skel.add_bone(bone("head", Some("neck"), Vec3::new(0.0, 0.55, 0.72), Vec3::new(0.0, 0.85, 0.7)))?;
    tag_metarig_bones(&mut skel, "spine", &["root", "spine", "neck"])?;
    tag_metarig_bones(&mut skel, "head", &["head"])?;
    for (side, x) in [("L", -0.15f32), ("R", 0.15f32)] {
        add_limb_feature(
            &mut skel,
            "leg",
            &[
                &format!("front_thigh.{side}"),
                &format!("front_shin.{side}"),
                &format!("front_foot.{side}"),
            ],
            "spine",
            Vec3::new(x, 0.35, 0.6),
            Vec3::new(0.0, 0.0, -1.0),
            [0.3, 0.28, 0.1],
        )?;
        add_limb_feature(
            &mut skel,
            "leg",
            &[
                &format!("back_thigh.{side}"),
                &format!("back_shin.{side}"),
                &format!("back_foot.{side}"),
            ],
            "root",
            Vec3::new(x, -0.45, 0.6),
            Vec3::new(0.0, 0.0, -1.0),
            [0.3, 0.28, 0.1],
        )?;
    }
    Ok(skel)
}

fn build_bird() -> Result<RigSkeleton, String> {
    let mut skel = RigSkeleton::new();
    skel.add_bone(bone("root", None, Vec3::new(0.0, -0.1, 0.45), Vec3::new(0.0, 0.1, 0.55)))?;
    skel.add_bone(bone("spine", Some("root"), Vec3::new(0.0, 0.1, 0.55), Vec3::new(0.0, 0.28, 0.68)))?;
    skel.add_bone(bone("head", Some("spine"), Vec3::new(0.0, 0.28, 0.68), Vec3::new(0.0, 0.42, 0.82)))?;
    tag_metarig_bones(&mut skel, "spine", &["root", "spine"])?;
    tag_metarig_bones(&mut skel, "head", &["head"])?;
    for side in ["L", "R"] {
        let sx = if side == "L" { -1.0 } else { 1.0 };
        add_limb_feature(
            &mut skel,
            "arm",
            &[
                &format!("wing_upper.{side}"),
                &format!("wing_lower.{side}"),
                &format!("wing_tip.{side}"),
            ],
            "spine",
            Vec3::new(sx * 0.08, 0.15, 0.6),
            Vec3::new(sx * 1.0, -0.1, 0.05),
            [0.45, 0.4, 0.3],
        )?;
        add_limb_feature(
            &mut skel,
            "leg",
            &[
                &format!("thigh.{side}"),
                &format!("shin.{side}"),
                &format!("foot.{side}"),
            ],
            "root",
            Vec3::new(sx * 0.06, 0.0, 0.45),
            Vec3::new(0.0, 0.0, -1.0),
            [0.2, 0.2, 0.08],
        )?;
    }
    Ok(skel)
}

fn build_fish() -> Result<RigSkeleton, String> {
    let mut skel = RigSkeleton::new();
    skel.add_bone(bone("root", None, Vec3::new(0.0, -0.5, 0.0), Vec3::new(0.0, -0.1, 0.0)))?;
    skel.add_bone(bone("spine", Some("root"), Vec3::new(0.0, -0.1, 0.0), Vec3::new(0.0, 0.35, 0.0)))?;
    skel.add_bone(bone("head", Some("spine"), Vec3::new(0.0, 0.35, 0.0), Vec3::new(0.0, 0.65, 0.0)))?;
    skel.add_bone(bone("tail_fin", Some("root"), Vec3::new(0.0, -0.5, 0.0), Vec3::new(0.0, -0.75, 0.18)))?;
    tag_metarig_bones(&mut skel, "spine", &["root", "spine"])?;
    tag_metarig_bones(&mut skel, "head", &["head"])?;
    Ok(skel)
}

// Keep BTreeSet import used by tag helper typing in docs builds.
#[allow(dead_code)]
fn _unused(_: BTreeSet<String>) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::generate::rigify::generate_rigify;

    #[test]
    fn catalog_presets_generate() {
        assert_eq!(metarig_catalog().len(), 4);
        for name in metarig_catalog() {
            let meta = build_metarig(name).unwrap();
            let out = generate_rigify(&meta).unwrap_or_else(|e| panic!("{name} generate: {e}"));
            assert!(out.skeleton.bones.contains_key("DEF-spine") || out.skeleton.bones.keys().any(|k| k.starts_with("DEF-")), "{name} DEF layer");
            assert!(out.constraints.iter().any(|e| e.name.starts_with("ik:")), "{name} ik entry");
            assert!(out.report.iter().any(|l| l.starts_with("stage8")), "{name} report");
            // Output skeleton evaluates cleanly.
            out.skeleton.evaluate_world_poses().unwrap();
        }
        // Human has face + symmetric limbs.
        let human = build_metarig("human").unwrap();
        assert!(human.bones.contains_key("upper_arm.L"));
        assert!(human.bones.contains_key("upper_arm.R"));
        assert!(human.bones.contains_key("foot.R"));
        let out = generate_rigify(&human).unwrap();
        assert!(out.skeleton.bones.contains_key("super_face"), "human face built");
        // Unknown preset errors with catalog hint.
        let err = build_metarig("dragon").unwrap_err();
        assert!(err.contains("[CHECK]") && err.contains("human"), "{err}");
    }

    #[test]
    fn feature_composers_tag_and_chain() {
        let mut skel = RigSkeleton::new();
        add_spine_head_feature(&mut skel, Vec3::ZERO, 0.3).unwrap();
        assert_eq!(skel.bones["head"].parent.as_deref(), Some("neck"));
        let ids = add_limb_feature(
            &mut skel,
            "arm",
            &["a1", "a2", "a3"],
            "chest",
            Vec3::new(0.2, 0.0, 0.6),
            Vec3::new(1.0, 0.0, 0.0),
            [0.3, 0.3, 0.1],
        )
        .unwrap();
        assert_eq!(ids, vec!["a1", "a2", "a3"]);
        assert_eq!(skel.bones["a2"].parent.as_deref(), Some("a1"));
        assert_eq!(skel.bones["a1"].tail, Vec3::new(0.5, 0.0, 0.6));
        // Generator accepts the composed features.
        let out = generate_rigify(&skel).unwrap();
        assert!(out.skeleton.bones.contains_key("DEF-a1"));
        assert!(out.skeleton.bones.contains_key("a3_ik"));
    }
}
