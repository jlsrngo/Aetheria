
use crate::core::graph::skeleton::{BoneWorldPose, RigSkeleton};
use glam::Vec3;
use std::collections::BTreeMap;

fn segment_segment_closest(p1: Vec3, q1: Vec3, p2: Vec3, q2: Vec3) -> (f32, f32, f32) {
    let d1 = q1 - p1;
    let d2 = q2 - p2;
    let r = p1 - p2;
    let a = d1.dot(d1);
    let e = d2.dot(d2);
    let f = d2.dot(r);
    let (mut s, mut t);
    if a <= 1e-12 && e <= 1e-12 {
        return (0.0, 0.0, r.length());
    }
    if a <= 1e-12 {
        s = 0.0;
        t = (f / e).clamp(0.0, 1.0);
    } else {
        let c = d1.dot(r);
        if e <= 1e-12 {
            t = 0.0;
            s = (-c / a).clamp(0.0, 1.0);
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            s = if denom > 1e-12 {
                ((b * f - c * e) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            t = (b * s + f) / e;
            if t < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            }
        }
    }
    let c1 = p1 + d1 * s;
    let c2 = p2 + d2 * t;
    (s, t, (c1 - c2).length())
}

pub fn pick_bone(
    poses: &BTreeMap<String, BoneWorldPose>,
    origin: Vec3,
    dir: Vec3,
    max_dist: f32,
) -> Option<(String, f32, f32)> {
    pick_bones_sorted(poses, origin, dir, max_dist)
        .into_iter()
        .min_by(|a, b| a.2.total_cmp(&b.2).then_with(|| a.1.total_cmp(&b.1)))
}

pub fn pick_bones_sorted(
    poses: &BTreeMap<String, BoneWorldPose>,
    origin: Vec3,
    dir: Vec3,
    max_dist: f32,
) -> Vec<(String, f32, f32)> {
    let d = dir.normalize_or_zero();
    if d.length_squared() <= 1e-12 {
        return Vec::new();
    }
    let ray_end = origin + d * 1.0e6;
    let mut hits: Vec<(String, f32, f32)> = Vec::new();
    for (id, pose) in poses.iter() {
        let (s, _t, dist) = segment_segment_closest(origin, ray_end, pose.world_head, pose.world_tail);
        if dist <= max_dist {
            let closest = pose.world_head.lerp(pose.world_tail, s);
            let ray_t = (closest - origin).dot(d);
            hits.push((id.clone(), ray_t, dist));
        }
    }
    hits.sort_by(|a, b| a.1.total_cmp(&b.1));
    hits
}

pub fn bones_in_box(
    poses: &BTreeMap<String, BoneWorldPose>,
    min: Vec3,
    max: Vec3,
) -> Vec<String> {
    let inside = |p: Vec3| {
        p.x >= min.x && p.x <= max.x && p.y >= min.y && p.y <= max.y && p.z >= min.z && p.z <= max.z
    };
    poses
        .iter()
        .filter(|(_, p)| inside(p.world_head) || inside(p.world_tail))
        .map(|(id, _)| id.clone())
        .collect()
}

pub fn bones_in_frustum(
    poses: &BTreeMap<String, BoneWorldPose>,
    planes: &[(Vec3, f32)],
) -> Vec<String> {
    let inside = |p: Vec3| planes.iter().all(|(n, d)| n.dot(p) + *d >= 0.0);
    poses
        .iter()
        .filter(|(_, p)| inside(p.world_head) || inside(p.world_tail))
        .map(|(id, _)| id.clone())
        .collect()
}

fn point_in_polygon(pt: (f32, f32), poly: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let n = poly.len();
    if n < 3 {
        return false;
    }
    for i in 0..n {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[(i + 1) % n];
        if (yi > pt.1) != (yj > pt.1) {
            let x_int = xi + (pt.1 - yi) * (xj - xi) / (yj - yi);
            if pt.0 < x_int {
                inside = !inside;
            }
        }
    }
    inside
}

pub fn bones_in_lasso(
    poses: &BTreeMap<String, BoneWorldPose>,
    polygon: &[(f32, f32)],
    right: Vec3,
    up: Vec3,
    origin: Vec3,
) -> Vec<String> {
    let project = |p: Vec3| -> (f32, f32) {
        let rel = p - origin;
        (rel.dot(right), rel.dot(up))
    };
    poses
        .iter()
        .filter(|(_, p)| {
            point_in_polygon(project(p.world_head), polygon)
                || point_in_polygon(project(p.world_tail), polygon)
        })
        .map(|(id, _)| id.clone())
        .collect()
}

pub fn bone_screen_positions(
    poses: &BTreeMap<String, BoneWorldPose>,
    right: Vec3,
    up: Vec3,
    origin: Vec3,
) -> BTreeMap<String, (f32, f32)> {
    poses
        .iter()
        .map(|(id, p)| {
            let rel = p.world_head - origin;
            (id.clone(), (rel.dot(right), rel.dot(up)))
        })
        .collect()
}

pub fn bones_to_selection_set(
    skel: &mut RigSkeleton,
    name: &str,
    ids: &[String],
) -> Result<usize, String> {
    let idx = match skel.selection_sets.iter().position(|s| s.name == name) {
        Some(i) => i,
        None => skel.add_selection_set(name)?,
    };
    skel.selection_sets[idx].bones.clear();
    for id in ids {
        if skel.bones.contains_key(id) {
            skel.selection_sets[idx].bones.insert(id.clone());
        }
    }
    Ok(idx)
}

pub fn set_collection_visible(skel: &mut RigSkeleton, index: usize, visible: bool) -> Result<(), String> {
    let Some(c) = skel.collections.get_mut(index) else {
        return Err(format!("[CHECK] set_collection_visible: index {index} out of range"));
    };
    c.visible = visible;
    Ok(())
}

pub fn set_collection_solo(skel: &mut RigSkeleton, index: usize, solo: bool) -> Result<(), String> {
    if index >= skel.collections.len() {
        return Err(format!("[CHECK] set_collection_solo: index {index} out of range"));
    }
    if solo {
        for c in &mut skel.collections {
            c.solo = false;
        }
    }
    skel.collections[index].solo = solo;
    Ok(())
}

pub fn bone_effectively_visible(skel: &RigSkeleton, bone_id: &str) -> bool {
    let any_solo = skel.collections.iter().any(|c| c.solo);
    let mut member_visible = false;
    let mut member_any = false;
    for c in &skel.collections {
        if c.bones.contains(bone_id) {
            member_any = true;
            if c.visible {
                member_visible = true;
            }
            if any_solo && c.solo {
                return true;
            }
        }
    }
    if any_solo {
        false
    } else if member_any {
        member_visible
    } else {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::graph::skeleton::RigBone;

    fn two_bones() -> (RigSkeleton, BTreeMap<String, BoneWorldPose>) {
        let mut skel = RigSkeleton::new();
        skel.add_bone(RigBone::new("near", None, Vec3::ZERO, Vec3::new(2.0, 0.0, 0.0)))
            .unwrap();
        skel.add_bone(RigBone::new(
            "far",
            None,
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(2.0, 1.0, 0.0),
        ))
        .unwrap();
        let poses = skel.evaluate_world_poses().unwrap();
        (skel, poses)
    }

    #[test]
    fn ray_picking_nearest_and_sorted() {
        let (_skel, poses) = two_bones();
        let hit = pick_bone(&poses, Vec3::new(1.0, 0.1, 5.0), Vec3::new(0.0, 0.0, -1.0), 0.3)
            .expect("bone within 0.3 of ray");
        assert_eq!(hit.0, "near");
        assert!((hit.1 - 5.0).abs() < 0.01, "ray t {}", hit.1);
        assert!((hit.2 - 0.1).abs() < 1e-4, "dist {}", hit.2);
        assert!(pick_bone(&poses, Vec3::new(1.0, 0.1, 5.0), Vec3::new(0.0, 0.0, -1.0), 0.05).is_none());
        let all = pick_bones_sorted(&poses, Vec3::new(1.0, 0.5, 5.0), Vec3::new(0.0, 0.0, -1.0), 0.6);
        assert_eq!(all.len(), 2);
        assert!(all.iter().any(|h| h.0 == "far"));
    }

    #[test]
    fn box_lasso_frustum_selection() {
        let (_skel, poses) = two_bones();
        let in_box = bones_in_box(&poses, Vec3::new(-0.1, -0.1, -0.1), Vec3::new(0.5, 0.5, 0.5));
        assert_eq!(in_box, vec!["near".to_string()], "only near head inside: {in_box:?}");
        let planes = vec![(Vec3::new(1.0, 0.0, 0.0), -0.5)];
        let in_frustum = bones_in_frustum(&poses, &planes);
        assert_eq!(in_frustum.len(), 2);
        let planes_none = vec![(Vec3::new(1.0, 0.0, 0.0), -3.0)];
        assert!(bones_in_frustum(&poses, &planes_none).is_empty());
        let polygon = vec![
            (-0.5, -0.5),
            (2.5, -0.5),
            (2.5, 0.5),
            (-0.5, 0.5),
        ];
        let lassoed = bones_in_lasso(&poses, &polygon, Vec3::X, Vec3::Y, Vec3::ZERO);
        assert_eq!(lassoed, vec!["near".to_string()], "lasso {lassoed:?}");
        let screen = bone_screen_positions(&poses, Vec3::X, Vec3::Y, Vec3::ZERO);
        assert_eq!(screen["far"], (0.0, 1.0));
    }

    #[test]
    fn collection_visibility_and_solo() {
        let (mut skel, _poses) = two_bones();
        let ci = skel.add_collection("near_only").unwrap();
        skel.assign_bone_to_collection("near", ci).unwrap();
        assert!(bone_effectively_visible(&skel, "near"));
        set_collection_visible(&mut skel, ci, false).unwrap();
        assert!(!bone_effectively_visible(&skel, "near"), "hidden collection hides bone");
        assert!(bone_effectively_visible(&skel, "far"), "non-member still visible");
        set_collection_visible(&mut skel, ci, true).unwrap();
        set_collection_solo(&mut skel, ci, true).unwrap();
        assert!(bone_effectively_visible(&skel, "near"));
        assert!(!bone_effectively_visible(&skel, "far"), "solo hides non-members");
        set_collection_solo(&mut skel, ci, false).unwrap();
        assert!(bone_effectively_visible(&skel, "far"));
        assert!(set_collection_visible(&mut skel, 99, true).is_err());
        let idx = bones_to_selection_set(&mut skel, "picked", &["near".into(), "missing".into()]).unwrap();
        assert!(skel.selection_sets[idx].bones.contains("near"));
        assert!(!skel.selection_sets[idx].bones.contains("missing"));
    }
}
