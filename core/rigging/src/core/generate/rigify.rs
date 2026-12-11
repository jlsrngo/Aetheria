//! Minimal Rigify-style rig generator (kernel parity K-RIG18, generator
//! minimal per owner decision). Eight stages:
//! 1. extract metarig features (`rigify_*` bone collections or numeric
//!    `rigify_type` custom-prop codes: 1=spine, 2=head, 3=arm, 4=leg,
//!    5=super_face)
//! 2. ORG layer (copy of the metarig chains)
//! 3. DEF layer (deforming copies driven by ORG)
//! 4. MCH layer (stretchy mechanism bones per segment)
//! 5. CTRL layer (FK controls named as the metarig bones, IK targets/poles)
//! 6. constraint wiring (IK chains on ORG, CopyTransforms ORG→DEF,
//!    CopyRotation FK→ORG switchable, StretchTo on MCH)
//! 7. face (super_face hierarchy under the head feature)
//! 8. register output (widget specs for K-RIG20 geometry + stage report)
//!
//! This is a minimal faithful subset of Blender Rigify, not a
//! bone-for-bone clone (documented deviation).

use crate::core::drivers::constraints::RigConstraint;
use crate::core::drivers::constraints_stack::{
    RigConstraintEntry, StretchVolumeMode,
};
use crate::core::graph::skeleton::{BoneCustomProp, RigBone, RigSkeleton};
use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Widget shape kind assigned to a control bone (geometry built in K-RIG20).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WidgetKind {
    Box,
    Sphere,
    Octahedron,
}

/// Widget assignment spec emitted by the generator (stage 8).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RigifyWidgetSpec {
    pub bone: String,
    pub kind: WidgetKind,
}

/// Generator output: assembled skeleton + constraint stack entries +
/// widget specs + stage report.
#[derive(Debug, Clone)]
pub struct RigifyOutput {
    pub skeleton: RigSkeleton,
    pub constraints: Vec<RigConstraintEntry>,
    pub widgets: Vec<RigifyWidgetSpec>,
    pub report: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FeatureKind {
    Spine,
    Head,
    Arm,
    Leg,
    SuperFace,
}

impl FeatureKind {
    fn from_tag(tag: &str) -> Option<Self> {
        match tag {
            "spine" => Some(Self::Spine),
            "head" => Some(Self::Head),
            "arm" => Some(Self::Arm),
            "leg" => Some(Self::Leg),
            "super_face" => Some(Self::SuperFace),
            _ => None,
        }
    }
    fn from_code(code: i64) -> Option<Self> {
        match code {
            1 => Some(Self::Spine),
            2 => Some(Self::Head),
            3 => Some(Self::Arm),
            4 => Some(Self::Leg),
            5 => Some(Self::SuperFace),
            _ => None,
        }
    }
    fn is_limb(self) -> bool {
        matches!(self, Self::Arm | Self::Leg)
    }
}

#[derive(Debug, Clone)]
struct Feature {
    kind: FeatureKind,
    bones: Vec<String>,
}

fn feature_kind_of(skel: &RigSkeleton, bone_id: &str, bone: &RigBone) -> Option<FeatureKind> {
    for coll in &skel.collections {
        if coll.bones.contains(bone_id) {
            if let Some(tag) = coll.name.strip_prefix("rigify_") {
                if let Some(kind) = FeatureKind::from_tag(tag) {
                    return Some(kind);
                }
            }
        }
    }
    if let Some(prop) = bone.custom_props.get("rigify_type") {
        let code = match prop {
            BoneCustomProp::Int { value, .. } => *value,
            BoneCustomProp::Float { value, .. } => *value as i64,
            BoneCustomProp::Bool { .. } => return None,
        };
        return FeatureKind::from_code(code);
    }
    None
}

fn depth_in(skel: &RigSkeleton, bone_id: &str, set: &std::collections::BTreeSet<String>) -> usize {
    let mut depth = 0usize;
    let mut cur = skel.bones.get(bone_id).and_then(|b| b.parent.clone());
    while let Some(p) = cur {
        if !set.contains(&p) {
            break;
        }
        depth += 1;
        cur = skel.bones.get(&p).and_then(|b| b.parent.clone());
    }
    depth
}

fn extract_features(meta: &RigSkeleton) -> Result<Vec<Feature>, String> {
    let mut by_kind: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    for (id, bone) in &meta.bones {
        if let Some(kind) = feature_kind_of(meta, id, bone) {
            let key = format!("{kind:?}");
            by_kind.entry(key).or_default().push(id.clone());
        }
    }
    if by_kind.is_empty() {
        return Err(
            "[CHECK] rigify: no metarig features (tag bones via 'rigify_*' collections or rigify_type custom props)"
                .into(),
        );
    }
    let mut features = Vec::new();
    for (key, mut ids) in by_kind {
        let kind = match key.as_str() {
            "Spine" => FeatureKind::Spine,
            "Head" => FeatureKind::Head,
            "Arm" => FeatureKind::Arm,
            "Leg" => FeatureKind::Leg,
            _ => FeatureKind::SuperFace,
        };
        let set: std::collections::BTreeSet<String> = ids.iter().cloned().collect();
        ids.sort_by(|a, b| {
            depth_in(meta, a, &set)
                .cmp(&depth_in(meta, b, &set))
                .then_with(|| a.cmp(b))
        });
        features.push(Feature { kind, bones: ids });
    }
    // Deterministic feature order: spine, limbs, head, super_face.
    let rank = |k: FeatureKind| match k {
        FeatureKind::Spine => 0,
        FeatureKind::Arm | FeatureKind::Leg => 1,
        FeatureKind::Head => 2,
        FeatureKind::SuperFace => 3,
    };
    features.sort_by_key(|f| rank(f.kind));
    Ok(features)
}

fn entry(name: impl Into<String>, kind: RigConstraint) -> RigConstraintEntry {
    RigConstraintEntry::new(name, kind)
}

/// Runs the minimal 8-stage Rigify-style generation (see module docs).
pub fn generate_rigify(meta: &RigSkeleton) -> Result<RigifyOutput, String> {
    let mut report: Vec<String> = Vec::new();
    // Stage 1: extract.
    let features = extract_features(meta)?;
    report.push(format!(
        "stage1 extract: {} feature(s) [{}]",
        features.len(),
        features
            .iter()
            .map(|f| format!("{:?}({})", f.kind, f.bones.len()))
            .collect::<Vec<_>>()
            .join(", ")
    ));

    let mut out = RigSkeleton::new();
    let mut constraints: Vec<RigConstraintEntry> = Vec::new();
    let mut widgets: Vec<RigifyWidgetSpec> = Vec::new();
    let mut fk_name: std::collections::BTreeMap<String, String> = Default::default(); // meta -> fk (same name)

    // Stage 5 (bones created first for parenting): FK controls keep metarig names.
    let mut fk_count = 0usize;
    for feat in &features {
        if feat.kind == FeatureKind::SuperFace {
            continue;
        }
        for id in &feat.bones {
            let mb = &meta.bones[id];
            let parent = mb.parent.clone().filter(|p| {
                mb.parent
                    .as_ref()
                    .is_some_and(|pp| out.bones.contains_key(pp))
            });
            let mut nb = RigBone::new(id.clone(), parent, mb.head, mb.tail);
            nb.deform = false;
            nb.connected = mb.connected;
            out.add_bone(nb).map_err(|e| format!("[CHECK] rigify fk layer: {e}"))?;
            fk_name.insert(id.clone(), id.clone());
            fk_count += 1;
        }
    }
    report.push(format!("stage5 controls(fk): {fk_count} bone(s)"));

    // Stages 2-4: ORG / DEF / MCH layers for spine + limb features.
    let mut org_count = 0usize;
    let mut def_count = 0usize;
    let mut mch_count = 0usize;
    for feat in &features {
        if feat.kind == FeatureKind::SuperFace || feat.kind == FeatureKind::Head {
            continue;
        }
        let mut prev_org: Option<String> = None;
        let mut prev_def: Option<String> = None;
        for (i, id) in feat.bones.iter().enumerate() {
            let mb = &meta.bones[id];
            let org_name = format!("ORG-{id}");
            let mut org = RigBone::new(
                org_name.clone(),
                prev_org.clone().or_else(|| {
                    mb.parent
                        .clone()
                        .filter(|p| out.bones.contains_key(p))
                }),
                mb.head,
                mb.tail,
            );
            org.deform = false;
            org.connected = mb.connected;
            out.add_bone(org).map_err(|e| format!("[CHECK] rigify org layer: {e}"))?;
            org_count += 1;

            let def_name = format!("DEF-{id}");
            let mut def = RigBone::new(def_name.clone(), prev_def.clone(), mb.head, mb.tail);
            def.deform = true;
            def.connected = mb.connected;
            out.add_bone(def).map_err(|e| format!("[CHECK] rigify def layer: {e}"))?;
            def_count += 1;

            if i > 0 {
                let prev_meta = &feat.bones[i - 1];
                let seg_name = format!("MCH-{prev_meta}");
                let mut mch = RigBone::new(
                    seg_name.clone(),
                    prev_org.clone(),
                    meta.bones[prev_meta].head,
                    mb.head,
                );
                mch.deform = false;
                mch.connected = true;
                out.add_bone(mch).map_err(|e| format!("[CHECK] rigify mech layer: {e}"))?;
                mch_count += 1;
            }
            prev_org = Some(org_name);
            prev_def = Some(def_name);
        }
    }
    report.push(format!("stage2 org: {org_count} bone(s)"));
    report.push(format!("stage3 def: {def_count} bone(s)"));
    report.push(format!("stage4 mech: {mch_count} bone(s)"));

    // Stage 6: constraint wiring (IK first so DEF copies see solved ORG).
    let mut wired = 0usize;
    for feat in &features {
        if feat.kind == FeatureKind::SuperFace || feat.kind == FeatureKind::Head {
            continue;
        }
        let first = feat.bones.first().cloned().unwrap_or_default();
        let last = feat.bones.last().cloned().unwrap_or_default();
        // IK chain on ORG bones toward the IK control (created below).
        let ik_ctrl = format!("{last}_ik");
        let pole_ctrl = format!("{last}_pole");
        let end_meta = &meta.bones[&last];
        let mut ik_bone = RigBone::new(
            ik_ctrl.clone(),
            None,
            end_meta.tail,
            end_meta.tail + (end_meta.tail - end_meta.head) * 0.3,
        );
        ik_bone.deform = false;
        out.add_bone(ik_bone).map_err(|e| format!("[CHECK] rigify ik ctrl: {e}"))?;
        // Pole behind the middle joint, opposite the bend plane normal.
        let mid_pos = if feat.bones.len() >= 2 {
            meta.bones[&feat.bones[feat.bones.len() / 2]].head
        } else {
            end_meta.head
        };
        let dir_upper = if feat.bones.len() >= 2 {
            meta.bones[&feat.bones[0]].rest_dir()
        } else {
            end_meta.rest_dir()
        };
        let ref_axis = if dir_upper.cross(Vec3::Z).length_squared() > 1e-6 {
            Vec3::Z
        } else {
            Vec3::X
        };
        let pole_dir = dir_upper.cross(ref_axis).normalize_or_zero();
        let pole_pos = mid_pos - pole_dir * end_meta.length() * 0.8;
        let mut pole_bone = RigBone::new(
            pole_ctrl.clone(),
            None,
            pole_pos,
            pole_pos + pole_dir * end_meta.length() * 0.2,
        );
        pole_bone.deform = false;
        out.add_bone(pole_bone).map_err(|e| format!("[CHECK] rigify pole ctrl: {e}"))?;

        constraints.push(entry(
            format!("ik:{first}"),
            RigConstraint::IkChain {
                name: format!("ik:{first}"),
                tip_bone: format!("ORG-{last}"),
                chain_len: feat.bones.len(),
                target: end_meta.tail,
                pole: Some(pole_pos),
                weight: 1.0,
                pole_angle_rad: 0.0,
                use_tail: true,
                rot_weight: 1.0,
                solver: crate::core::drivers::constraints::IkSolverKind::Fabrik,
                target_bone: Some(ik_ctrl.clone()),
            },
        ));
        wired += 1;
        // FK -> ORG copy rotation (switchable) + ORG -> DEF copy transforms.
        for id in &feat.bones {
            constraints.push(entry(
                format!("fk_copy:{first}:{id}"),
                RigConstraint::CopyRotation {
                    name: format!("fk_copy:{first}:{id}"),
                    bone: format!("ORG-{id}"),
                    source: id.clone(),
                    mix: crate::core::drivers::constraints_stack::CopyMixMode::Replace,
                    influence: 1.0,
                },
            ));
            constraints.push(entry(
                format!("def_copy:{id}"),
                RigConstraint::CopyTransforms {
                    name: format!("def_copy:{id}"),
                    bone: format!("DEF-{id}"),
                    source: format!("ORG-{id}"),
                    influence: 1.0,
                },
            ));
            wired += 2;
        }
        // StretchTo on MCH segments (ORG head-to-head).
        for w in feat.bones.windows(2) {
            let (a, b) = (&w[0], &w[1]);
            constraints.push(entry(
                format!("stretch:{a}"),
                RigConstraint::StretchTo {
                    name: format!("stretch:{a}"),
                    bone: format!("MCH-{a}"),
                    target_bone: format!("ORG-{b}"),
                    rest_length: meta.bones[a].length(),
                    bulge: 1.0,
                    volume_mode: StretchVolumeMode::Xz,
                    influence: 1.0,
                },
            ));
            wired += 1;
        }
        let _ = first;
    }
    report.push(format!("stage6 constraints: {wired} entr(ies)"));

    // Stage 7: face (super_face under head feature if present).
    let mut face_added = 0usize;
    let head_feat = features.iter().find(|f| f.kind == FeatureKind::Head);
    let super_feat = features.iter().find(|f| f.kind == FeatureKind::SuperFace);
    if head_feat.is_some() || super_feat.is_some() {
        let anchor_id = super_feat
            .and_then(|f| f.bones.first().cloned())
            .or_else(|| head_feat.and_then(|f| f.bones.first().cloned()))
            .unwrap_or_default();
        if let Some(anchor) = meta.bones.get(&anchor_id) {
            let center = anchor.head.lerp(anchor.tail, 0.5);
            let up = anchor.rest_dir();
            let fwd_raw = up.cross(Vec3::X);
            let forward = if fwd_raw.length_squared() > 1e-6 {
                fwd_raw.normalize()
            } else {
                Vec3::Y
            };
            let scale = (anchor.length() * 0.5).max(1e-4);
            let created = out.build_super_face(center, forward, up, scale)?;
            face_added = created.len();
            if let Some(fk_head) = head_feat.and_then(|f| f.bones.first()).cloned() {
                if let Some(sf) = out.bones.get_mut("super_face") {
                    sf.parent = Some(fk_head);
                }
            }
            report.push(format!("stage7 face: super_face built ({face_added} bones)"));
        }
    }
    if face_added == 0 {
        report.push("stage7 face: skipped (no head/super_face feature)".into());
    }

    // Stage 8: register widgets + finalize report.
    for (id, bone) in &out.bones {
        let kind = if bone.id.contains("_pole") {
            WidgetKind::Octahedron
        } else if bone.id.ends_with("_ik") {
            WidgetKind::Sphere
        } else if bone.id.starts_with("ORG-")
            || bone.id.starts_with("DEF-")
            || bone.id.starts_with("MCH-")
        {
            continue;
        } else {
            WidgetKind::Box
        };
        let _ = id;
        widgets.push(RigifyWidgetSpec {
            bone: bone.id.clone(),
            kind,
        });
    }
    report.push(format!(
        "stage8 register: {} widget spec(s), {} bone(s), {} constraint(s)",
        widgets.len(),
        out.bones.len(),
        constraints.len()
    ));

    Ok(RigifyOutput {
        skeleton: out,
        constraints,
        widgets,
        report,
    })
}

/// Applies an IK/FK switch value: `ik:{first}` entry influence = `value`,
/// `fk_copy:{first}…` entries influence = `1 - value` (spine/limb group by
/// first metarig bone name). Returns adjusted entry count.
pub fn apply_ik_fk_switch(
    entries: &mut [RigConstraintEntry],
    limb_first_bone: &str,
    value: f32,
) -> usize {
    let ik_name = format!("ik:{limb_first_bone}");
    let fk_prefix = format!("fk_copy:{limb_first_bone}:");
    let v = value.clamp(0.0, 1.0);
    let mut adjusted = 0usize;
    for e in entries.iter_mut() {
        if e.name == ik_name {
            e.influence = v;
            adjusted += 1;
        } else if e.name.starts_with(&fk_prefix) {
            e.influence = 1.0 - v;
            adjusted += 1;
        }
    }
    adjusted
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::graph::skeleton::BoneCustomProp;
    use glam::Vec3;

    fn meta_bone(id: &str, parent: Option<&str>, head: Vec3, tail: Vec3) -> RigBone {
        RigBone::new(id, parent.map(|p| p.to_string()), head, tail)
    }

    fn tag(skel: &mut RigSkeleton, coll: &str, ids: &[&str]) {
        let bones: std::collections::BTreeSet<String> =
            ids.iter().map(|s| s.to_string()).collect();
        skel.collections.push(crate::core::graph::skeleton::BoneCollection {
            name: coll.into(),
            visible: true,
            solo: false,
            bones,
        });
    }

    fn demo_meta() -> RigSkeleton {
        let mut skel = RigSkeleton::new();
        skel.add_bone(meta_bone("spine", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0)))
            .unwrap();
        skel.add_bone(meta_bone(
            "chest",
            Some("spine"),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 2.0, 0.0),
        ))
        .unwrap();
        skel.add_bone(meta_bone(
            "neck",
            Some("chest"),
            Vec3::new(0.0, 2.0, 0.0),
            Vec3::new(0.0, 2.6, 0.0),
        ))
        .unwrap();
        skel.add_bone(meta_bone(
            "head",
            Some("neck"),
            Vec3::new(0.0, 2.6, 0.0),
            Vec3::new(0.0, 3.4, 0.0),
        ))
        .unwrap();
        skel.add_bone(meta_bone(
            "upper_arm.L",
            Some("chest"),
            Vec3::new(0.3, 2.0, 0.0),
            Vec3::new(1.3, 2.0, 0.0),
        ))
        .unwrap();
        skel.add_bone(meta_bone(
            "forearm.L",
            Some("upper_arm.L"),
            Vec3::new(1.3, 2.0, 0.0),
            Vec3::new(2.3, 2.0, 0.0),
        ))
        .unwrap();
        skel.add_bone(meta_bone(
            "hand.L",
            Some("forearm.L"),
            Vec3::new(2.3, 2.0, 0.0),
            Vec3::new(2.8, 2.0, 0.0),
        ))
        .unwrap();
        tag(&mut skel, "rigify_spine", &["spine", "chest", "neck"]);
        tag(&mut skel, "rigify_head", &["head"]);
        tag(
            &mut skel,
            "rigify_arm",
            &["upper_arm.L", "forearm.L", "hand.L"],
        );
        skel
    }

    #[test]
    fn rigify_generates_layers_controls_and_switch() {
        let meta = demo_meta();
        let out = generate_rigify(&meta).unwrap();
        assert!(out.report.len() >= 8, "8-stage report: {:?}", out.report);
        // Layers present.
        assert!(out.skeleton.bones.contains_key("ORG-spine"));
        assert!(out.skeleton.bones.contains_key("DEF-spine"));
        assert!(out.skeleton.bones["DEF-spine"].deform);
        assert!(!out.skeleton.bones["ORG-spine"].deform);
        assert!(out.skeleton.bones.contains_key("MCH-spine"));
        assert!(out.skeleton.bones.contains_key("spine"), "FK ctrl keeps meta name");
        assert!(out.skeleton.bones.contains_key("hand.L_ik"));
        assert!(out.skeleton.bones.contains_key("hand.L_pole"));
        // Face built under head FK.
        assert!(out.skeleton.bones.contains_key("super_face"));
        assert!(out.skeleton.bones.contains_key("eye.L"));
        assert_eq!(out.skeleton.bones["super_face"].parent.as_deref(), Some("head"));
        // Constraint entries: IK with dynamic target bone + copy entries.
        let ik = out
            .constraints
            .iter()
            .find(|e| e.name == "ik:upper_arm.L")
            .expect("arm ik entry");
        match &ik.kind {
            RigConstraint::IkChain { target_bone, .. } => {
                assert_eq!(target_bone.as_deref(), Some("hand.L_ik"));
            }
            _ => panic!("ik entry kind"),
        }
        assert!(out
            .constraints
            .iter()
            .any(|e| e.name == "def_copy:spine"));
        assert!(out.widgets.iter().any(|w| w.bone == "hand.L_ik"));

        // IK/FK switch flips influences.
        let mut entries = out.constraints.clone();
        let n = apply_ik_fk_switch(&mut entries, "upper_arm.L", 1.0);
        assert!(n >= 4, "switch adjusted {n} entries");
        let ik_e = entries.iter().find(|e| e.name == "ik:upper_arm.L").unwrap();
        assert_eq!(ik_e.influence, 1.0);
        let fk_e = entries
            .iter()
            .find(|e| e.name == "fk_copy:upper_arm.L:upper_arm.L")
            .unwrap();
        assert_eq!(fk_e.influence, 0.0);

        // Runtime: move IK target, DEF wrist follows toward it.
        let mut skel = out.skeleton.clone();
        let before = {
            let poses = skel.evaluate_world_poses().unwrap();
            poses["DEF-hand.L"].world_tail
        };
        // Move ik ctrl down 1 unit (its local_pos offsets from rest head).
        skel.bones.get_mut("hand.L_ik").unwrap().local_pos.y -= 1.0;
        crate::core::drivers::constraints_stack::evaluate_rig_constraint_entries(
            &mut skel,
            &std::collections::BTreeMap::new(),
            &entries,
        )
        .unwrap();
        let poses = skel.evaluate_world_poses().unwrap();
        let ik_tail_before = Vec3::new(2.8, 2.0, 0.0);
        let ik_tail_after = poses["hand.L_ik"].world_tail;
        let d_before = (before - ik_tail_after).length();
        let d_after = (poses["DEF-hand.L"].world_tail - ik_tail_after).length();
        assert!(
            d_after < d_before - 0.1,
            "DEF wrist must chase ik target: before={d_before} after={d_after} (ik at {ik_tail_after:?}, rest {ik_tail_before:?})"
        );
    }

    #[test]
    fn rigify_rejects_empty_metarig() {
        let skel = RigSkeleton::new();
        let err = generate_rigify(&skel).unwrap_err();
        assert!(err.contains("[CHECK]"), "{err}");
    }
}
