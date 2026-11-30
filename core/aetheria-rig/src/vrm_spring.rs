//! Stateless deterministic VRM 0.x / VRM 1.0 SpringBone physics for anime hair,
//! ribbons, scarves, capes, and skirts on `.vrm` and `.glb` characters.

use crate::gltf_model::GltfNode;
use glam::{Mat4, Quat, Vec3};
use serde_json::Value;
use std::collections::HashSet;

#[derive(Debug, Clone)]
pub struct VrmSpringJoint {
    pub node_idx: usize,
    pub stiffness: f32,
    pub gravity_power: f32,
    pub gravity_dir: Vec3,
    pub drag_force: f32,
    pub bone_length: f32,
    pub rest_local_dir: Vec3,
}

#[derive(Debug, Clone)]
pub struct VrmSpringChain {
    pub name: String,
    pub joints: Vec<VrmSpringJoint>,
}

fn children_of(nodes: &[GltfNode], parent_idx: usize) -> Vec<usize> {
    nodes
        .iter()
        .enumerate()
        .filter_map(|(i, n)| (n.parent == Some(parent_idx)).then_some(i))
        .collect()
}

fn infer_rest_dir_and_len(nodes: &[GltfNode], node_idx: usize) -> (Vec3, f32) {
    let kids = children_of(nodes, node_idx);
    if let Some(&first_child) = kids.first() {
        let t = nodes[first_child].rest_t;
        let len = t.length();
        if len > 1e-4 {
            return (t / len, len.clamp(0.03, 0.45));
        }
    }
    (Vec3::NEG_Y, 0.12)
}

fn expand_chain_from_root(
    nodes: &[GltfNode],
    root_idx: usize,
    stiffness: f32,
    gravity_power: f32,
    gravity_dir: Vec3,
    drag_force: f32,
    visited: &mut HashSet<usize>,
) -> Vec<VrmSpringJoint> {
    let mut chain = Vec::new();
    let mut cur = Some(root_idx);
    let mut guard = 0usize;
    while let Some(ni) = cur {
        if ni >= nodes.len() || guard > 16 || !visited.insert(ni) {
            break;
        }
        guard += 1;
        let (rest_local_dir, bone_length) = infer_rest_dir_and_len(nodes, ni);
        chain.push(VrmSpringJoint {
            node_idx: ni,
            stiffness: stiffness.clamp(0.05, 4.0),
            gravity_power: gravity_power.clamp(0.0, 2.5),
            gravity_dir: if gravity_dir.length_squared() > 1e-4 {
                gravity_dir.normalize()
            } else {
                Vec3::NEG_Y
            },
            drag_force: drag_force.clamp(0.05, 0.95),
            bone_length,
            rest_local_dir,
        });
        let kids = children_of(nodes, ni);
        cur = kids.first().copied();
    }
    chain
}

fn parse_vec3_json(v: Option<&Value>, fallback: Vec3) -> Vec3 {
    let Some(v) = v else { return fallback };
    if let Some(arr) = v.as_array() {
        if arr.len() >= 3 {
            let x = arr[0].as_f64().unwrap_or(fallback.x as f64) as f32;
            let y = arr[1].as_f64().unwrap_or(fallback.y as f64) as f32;
            let z = arr[2].as_f64().unwrap_or(fallback.z as f64) as f32;
            return Vec3::new(x, y, z);
        }
    } else if let Some(obj) = v.as_object() {
        let x = obj.get("x").and_then(|x| x.as_f64()).unwrap_or(fallback.x as f64) as f32;
        let y = obj.get("y").and_then(|x| x.as_f64()).unwrap_or(fallback.y as f64) as f32;
        let z = obj.get("z").and_then(|x| x.as_f64()).unwrap_or(fallback.z as f64) as f32;
        return Vec3::new(x, y, z);
    }
    fallback
}

/// Parses VRM 0.x (`secondaryAnimation.boneGroups`), VRM 1.0 (`VRMC_springBone.springs`),
/// or fallback `.glb` secondary cloth/hair bone names into `VrmSpringChain`s.
pub fn parse_vrm_spring_chains(nodes: &[GltfNode], raw_json: Option<&Value>) -> Vec<VrmSpringChain> {
    let mut chains = Vec::new();
    let mut visited = HashSet::new();

    // 1. VRM 0.x `extensions.VRM.secondaryAnimation.boneGroups`
    if let Some(groups) = raw_json.and_then(|v| {
        v.get("extensions")?
            .get("VRM")?
            .get("secondaryAnimation")?
            .get("boneGroups")?
            .as_array()
    }) {
        for (gi, g) in groups.iter().enumerate() {
            let stiffness = g.get("stiffiness").or_else(|| g.get("stiffness")).and_then(|x| x.as_f64()).unwrap_or(1.0) as f32;
            let gravity_power = g.get("gravityPower").and_then(|x| x.as_f64()).unwrap_or(0.35) as f32;
            let gravity_dir = parse_vec3_json(g.get("gravityDir"), Vec3::NEG_Y);
            let drag_force = g.get("dragForce").and_then(|x| x.as_f64()).unwrap_or(0.4) as f32;
            let comment = g.get("comment").and_then(|x| x.as_str()).unwrap_or("");
            if let Some(bones) = g.get("bones").and_then(|x| x.as_array()) {
                for b in bones {
                    if let Some(ni) = b.as_u64().map(|x| x as usize) {
                        let joints = expand_chain_from_root(
                            nodes,
                            ni,
                            stiffness,
                            gravity_power,
                            gravity_dir,
                            drag_force,
                            &mut visited,
                        );
                        if !joints.is_empty() {
                            chains.push(VrmSpringChain {
                                name: if comment.is_empty() {
                                    format!("vrm0_spring_{}_{}", gi, ni)
                                } else {
                                    comment.to_string()
                                },
                                joints,
                            });
                        }
                    }
                }
            }
        }
    }

    // 2. VRM 1.0 `extensions.VRMC_springBone.springs`
    if let Some(springs) = raw_json.and_then(|v| {
        v.get("extensions")?
            .get("VRMC_springBone")?
            .get("springs")?
            .as_array()
    }) {
        for (si, sp) in springs.iter().enumerate() {
            let name = sp
                .get("name")
                .and_then(|x| x.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| format!("vrm1_spring_{}", si));
            let mut joints = Vec::new();
            if let Some(js) = sp.get("joints").and_then(|x| x.as_array()) {
                for j in js {
                    let Some(ni) = j.get("node").and_then(|x| x.as_u64()).map(|x| x as usize) else {
                        continue;
                    };
                    if ni >= nodes.len() || !visited.insert(ni) {
                        continue;
                    }
                    let (rest_local_dir, bone_length) = infer_rest_dir_and_len(nodes, ni);
                    joints.push(VrmSpringJoint {
                        node_idx: ni,
                        stiffness: j.get("stiffness").and_then(|x| x.as_f64()).unwrap_or(1.0) as f32,
                        gravity_power: j.get("gravityPower").and_then(|x| x.as_f64()).unwrap_or(0.35) as f32,
                        gravity_dir: parse_vec3_json(j.get("gravityDir"), Vec3::NEG_Y),
                        drag_force: j.get("dragForce").and_then(|x| x.as_f64()).unwrap_or(0.4) as f32,
                        bone_length,
                        rest_local_dir,
                    });
                }
            }
            if !joints.is_empty() {
                chains.push(VrmSpringChain { name, joints });
            }
        }
    }

    // 3. Fallback secondary bone name heuristic for non-VRM `.glb` anime models (hair/cape/scarf/skirt/ribbon)
    if chains.is_empty() {
        for (ni, n) in nodes.iter().enumerate() {
            let low = n.name.to_ascii_lowercase();
            let is_secondary = ["hair", "ponytail", "scarf", "cape", "cloak", "skirt", "ribbon", "tail", "sleeve"]
                .iter()
                .any(|kw| low.contains(kw));
            if !is_secondary {
                continue;
            }
            let parent_is_secondary = n.parent.is_some_and(|p| visited.contains(&p));
            if parent_is_secondary || visited.contains(&ni) {
                continue;
            }
            let joints = expand_chain_from_root(nodes, ni, 0.85, 0.42, Vec3::NEG_Y, 0.38, &mut visited);
            if !joints.is_empty() {
                chains.push(VrmSpringChain {
                    name: n.name.clone(),
                    joints,
                });
            }
        }
    }

    chains
}

/// Evaluates stateless deterministic VRM SpringBone sway (gravity + actor momentum + gentle anime wind)
/// and applies local rotational offsets directly into `node_r`.
pub fn apply_vrm_spring_bones(
    chains: &[VrmSpringChain],
    nodes: &[GltfNode],
    base_world_mats: &[Mat4],
    actor_world_vel: Vec3,
    t_sec: f32,
    node_r: &mut [Quat],
) {
    if chains.is_empty() {
        return;
    }
    const STEPS: usize = 32;
    const DT: f32 = 1.0 / 60.0;
    let start_t = (t_sec - (STEPS as f32) * DT).max(0.0);

    for (ci, chain) in chains.iter().enumerate() {
        let phase_seed = ci as f32 * 1.37;
        // Track accumulated chain rotation down multi-joint chains (e.g. TailHair, RoboWire)
        // so child joints stay continuous and kink-free instead of using stale base rotations.
        let mut acc_world_delta = Quat::IDENTITY;
        for (ji, joint) in chain.joints.iter().enumerate() {
            let ni = joint.node_idx;
            if ni >= nodes.len() || ni >= base_world_mats.len() {
                continue;
            }
            let (_, base_world_rot, base_pos) = base_world_mats[ni].to_scale_rotation_translation();
            let cur_base_rot = (acc_world_delta * base_world_rot).normalize();
            let rest_world_dir = (cur_base_rot * joint.rest_local_dir).normalize_or_zero();
            if rest_world_dir.length_squared() < 1e-4 {
                continue;
            }

            let len = joint.bone_length.max(0.04);
            let mut prev_tip = base_pos + rest_world_dir * len;
            let mut cur_tip = prev_tip;
            let depth_gain = 1.0 + (ji as f32) * 0.22;
            let smooth_drag = joint.drag_force.clamp(0.42, 0.78);
            let walk_speed = actor_world_vel.length().clamp(0.0, 2.5);

            // Critically-damped stateless Verlet integration (visible Ghibli/anime breeze + step bounce, zero jitter)
            for step in 0..=STEPS {
                let tau = start_t + step as f32 * DT;
                let vel = (cur_tip - prev_tip) * (1.0 - smooth_drag);
                prev_tip = cur_tip;

                // Expressive low-frequency anime breeze traveling smoothly down hair & dangling cables
                let gust_wave = (tau * 1.75 - ji as f32 * 0.52 + phase_seed).sin() * 0.72
                    + (tau * 2.95 - ji as f32 * 0.35 + phase_seed * 0.6).cos() * 0.28;
                let wind = Vec3::new(
                    0.58 * gust_wave,
                    0.16 * gust_wave.abs(),
                    -0.68 * (0.40 + 0.60 * gust_wave.abs()),
                ) * depth_gain;

                // Step-bounce & hip-sway secondary impulse during locomotion (makes hair & cable bounce per step!)
                let step_bounce = if walk_speed > 0.08 {
                    Vec3::new(
                        (tau * 3.6 - ji as f32 * 0.4 + phase_seed).cos() * walk_speed * 0.95,
                        (tau * 7.2 - ji as f32 * 0.35).sin() * walk_speed * 1.45,
                        0.0,
                    ) * depth_gain
                } else {
                    Vec3::ZERO
                };

                // External acceleration: gravity + inertial lag opposite to velocity + step bounce + anime breeze
                let inertia = -actor_world_vel.clamp_length_max(2.5) * (2.15 * depth_gain);
                let grav = joint.gravity_dir * (joint.gravity_power * 2.8);
                let restore = rest_world_dir * (joint.stiffness * 3.8);

                let next_tip =
                    cur_tip + vel + (restore + grav + inertia + wind + step_bounce) * (DT * DT);
                let dir = (next_tip - base_pos).normalize_or_zero();
                cur_tip = base_pos
                    + if dir.length_squared() > 1e-4 {
                        dir * len
                    } else {
                        rest_world_dir * len
                    };
            }

            let final_dir = (cur_tip - base_pos).normalize_or_zero();
            if final_dir.length_squared() > 1e-4 {
                let mut delta_world = Quat::from_rotation_arc(rest_world_dir, final_dir);
                // Smooth per-joint bend clamp (<= 34 deg) so multi-joint tails/wires curve smoothly
                let (axis, angle) = delta_world.to_axis_angle();
                if angle > 0.60 {
                    delta_world = Quat::from_axis_angle(axis, 0.60);
                }
                let parent_world_rot = nodes[ni]
                    .parent
                    .and_then(|p| base_world_mats.get(p))
                    .map(|m| (acc_world_delta * m.to_scale_rotation_translation().1).normalize())
                    .unwrap_or(Quat::IDENTITY);
                let delta_local =
                    (parent_world_rot.inverse() * delta_world * parent_world_rot).normalize();
                node_r[ni] = (delta_local * node_r[ni]).normalize();
                acc_world_delta = (delta_world * acc_world_delta).normalize();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vrm0_and_vrm1_spring_bones_and_simulates_deterministic_trail() {
        let nodes = vec![
            GltfNode {
                name: "Head".into(),
                parent: None,
                rest_t: Vec3::new(0.0, 1.4, 0.0),
                rest_r: Quat::IDENTITY,
                rest_s: Vec3::ONE,
                mesh_idx: None,
                skin_idx: None,
            },
            GltfNode {
                name: "HairBack_01".into(),
                parent: Some(0),
                rest_t: Vec3::new(0.0, -0.05, -0.10),
                rest_r: Quat::IDENTITY,
                rest_s: Vec3::ONE,
                mesh_idx: None,
                skin_idx: None,
            },
            GltfNode {
                name: "HairBack_02".into(),
                parent: Some(1),
                rest_t: Vec3::new(0.0, -0.14, -0.02),
                rest_r: Quat::IDENTITY,
                rest_s: Vec3::ONE,
                mesh_idx: None,
                skin_idx: None,
            },
        ];
        let vrm1_json = serde_json::json!({
            "extensions": {
                "VRMC_springBone": {
                    "springs": [{
                        "name": "HairTail",
                        "joints": [
                            { "node": 1, "stiffness": 0.6, "gravityPower": 0.4, "dragForce": 0.35 },
                            { "node": 2, "stiffness": 0.4, "gravityPower": 0.5, "dragForce": 0.35 }
                        ]
                    }]
                }
            }
        });
        let chains = parse_vrm_spring_chains(&nodes, Some(&vrm1_json));
        assert_eq!(chains.len(), 1);
        assert_eq!(chains[0].joints.len(), 2);

        let base_mats = vec![
            Mat4::from_translation(Vec3::new(0.0, 1.4, 0.0)),
            Mat4::from_translation(Vec3::new(0.0, 1.35, -0.10)),
            Mat4::from_translation(Vec3::new(0.0, 1.21, -0.12)),
        ];
        let mut r_a = vec![Quat::IDENTITY; 3];
        let mut r_b = vec![Quat::IDENTITY; 3];
        let run_vel = Vec3::new(0.0, 0.0, 2.2); // running forward +Z -> hair must stream backward -Z
        apply_vrm_spring_bones(&chains, &nodes, &base_mats, run_vel, 1.25, &mut r_a);
        apply_vrm_spring_bones(&chains, &nodes, &base_mats, run_vel, 1.25, &mut r_b);

        assert!((r_a[1].dot(r_b[1]).abs() - 1.0).abs() < 1e-5, "spring simulation must be deterministic");
        let deflected_dir = r_a[1] * Vec3::NEG_Y;
        assert!(
            deflected_dir.z < -0.08,
            "expected hair bone to trail backward (-Z) during +Z sprint, got {:?}",
            deflected_dir
        );
    }
}
