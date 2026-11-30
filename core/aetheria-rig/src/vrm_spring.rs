//! Stateless deterministic VRM 0.x / VRM 1.0 SpringBone physics for anime hair,
//! ribbons, scarves, capes, and skirts on `.vrm` and `.glb` characters.

use crate::gltf_model::GltfNode;
use glam::{Mat4, Quat, Vec3};
use serde_json::Value;
use std::collections::HashSet;

#[derive(Debug, Clone)]
pub struct VrmSpringCollider {
    pub node_idx: usize,
    pub offset: Vec3,
    pub tail: Option<Vec3>,
    pub radius: f32,
}

#[derive(Debug, Clone)]
pub struct VrmSpringJoint {
    pub node_idx: usize,
    pub stiffness: f32,
    pub gravity_power: f32,
    pub gravity_dir: Vec3,
    pub drag_force: f32,
    pub hit_radius: f32,
    pub bone_length: f32,
    pub rest_local_dir: Vec3,
}

#[derive(Debug, Clone)]
pub struct VrmSpringChain {
    pub name: String,
    pub joints: Vec<VrmSpringJoint>,
    pub colliders: Vec<VrmSpringCollider>,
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
    hit_radius: f32,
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
            hit_radius: hit_radius.clamp(0.0, 0.25),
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

    // 1. VRM 0.x `extensions.VRM.secondaryAnimation.{colliderGroups, boneGroups}`
    if let Some(sec) = raw_json.and_then(|v| v.get("extensions")?.get("VRM")?.get("secondaryAnimation")) {
        let mut vrm0_groups: Vec<Vec<VrmSpringCollider>> = Vec::new();
        if let Some(cgroups) = sec.get("colliderGroups").and_then(Value::as_array) {
            for cg in cgroups {
                let mut cols = Vec::new();
                if let Some(ni) = cg.get("node").and_then(Value::as_u64).map(|x| x as usize) {
                    if ni < nodes.len() {
                        if let Some(arr) = cg.get("colliders").and_then(Value::as_array) {
                            for c in arr {
                                let off = parse_vec3_json(c.get("offset"), Vec3::ZERO);
                                let radius = c.get("radius").and_then(Value::as_f64).unwrap_or(0.04) as f32;
                                cols.push(VrmSpringCollider {
                                    node_idx: ni,
                                    offset: off,
                                    tail: None,
                                    radius: radius.clamp(0.002, 0.8),
                                });
                            }
                        }
                    }
                }
                vrm0_groups.push(cols);
            }
        }
        if let Some(groups) = sec.get("boneGroups").and_then(Value::as_array) {
            for (gi, g) in groups.iter().enumerate() {
                let stiffness = g.get("stiffiness").or_else(|| g.get("stiffness")).and_then(|x| x.as_f64()).unwrap_or(1.0) as f32;
                let gravity_power = g.get("gravityPower").and_then(|x| x.as_f64()).unwrap_or(0.35) as f32;
                let gravity_dir = parse_vec3_json(g.get("gravityDir"), Vec3::NEG_Y);
                let drag_force = g.get("dragForce").and_then(|x| x.as_f64()).unwrap_or(0.4) as f32;
                let hit_radius = g.get("hitRadius").and_then(Value::as_f64).unwrap_or(0.025) as f32;
                let comment = g.get("comment").and_then(|x| x.as_str()).unwrap_or("");
                let mut chain_colliders = Vec::new();
                if let Some(cg_ids) = g.get("colliderGroups").and_then(Value::as_array) {
                    for idv in cg_ids {
                        if let Some(id) = idv.as_u64().map(|x| x as usize) {
                            if let Some(cols) = vrm0_groups.get(id) {
                                chain_colliders.extend(cols.iter().cloned());
                            }
                        }
                    }
                }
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
                                hit_radius,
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
                                    colliders: chain_colliders.clone(),
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    // 2. VRM 1.0 `extensions.VRMC_springBone.{colliders, colliderGroups, springs}`
    if let Some(sb) = raw_json.and_then(|v| v.get("extensions")?.get("VRMC_springBone")) {
        let mut vrm1_colliders: Vec<Option<VrmSpringCollider>> = Vec::new();
        if let Some(cols) = sb.get("colliders").and_then(Value::as_array) {
            for c in cols {
                let parsed = (|| -> Option<VrmSpringCollider> {
                    let ni = c.get("node").and_then(Value::as_u64)? as usize;
                    if ni >= nodes.len() {
                        return None;
                    }
                    let shape = c.get("shape")?;
                    if let Some(sph) = shape.get("sphere") {
                        Some(VrmSpringCollider {
                            node_idx: ni,
                            offset: parse_vec3_json(sph.get("offset"), Vec3::ZERO),
                            tail: None,
                            radius: (sph.get("radius").and_then(Value::as_f64).unwrap_or(0.05) as f32).clamp(0.002, 0.8),
                        })
                    } else if let Some(cap) = shape.get("capsule") {
                        Some(VrmSpringCollider {
                            node_idx: ni,
                            offset: parse_vec3_json(cap.get("offset"), Vec3::ZERO),
                            tail: Some(parse_vec3_json(cap.get("tail"), Vec3::ZERO)),
                            radius: (cap.get("radius").and_then(Value::as_f64).unwrap_or(0.05) as f32).clamp(0.002, 0.8),
                        })
                    } else {
                        None
                    }
                })();
                vrm1_colliders.push(parsed);
            }
        }
        let mut vrm1_groups: Vec<Vec<VrmSpringCollider>> = Vec::new();
        if let Some(cgroups) = sb.get("colliderGroups").and_then(Value::as_array) {
            for cg in cgroups {
                let mut cols = Vec::new();
                if let Some(ids) = cg.get("colliders").and_then(Value::as_array) {
                    for ci in ids {
                        if let Some(idx) = ci.as_u64().map(|x| x as usize) {
                            if let Some(Some(col)) = vrm1_colliders.get(idx) {
                                cols.push(col.clone());
                            }
                        }
                    }
                }
                vrm1_groups.push(cols);
            }
        }
        if let Some(springs) = sb.get("springs").and_then(Value::as_array) {
            for (si, sp) in springs.iter().enumerate() {
                let name = sp
                    .get("name")
                    .and_then(|x| x.as_str())
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("vrm1_spring_{}", si));
                let mut chain_colliders = Vec::new();
                if let Some(cg_ids) = sp.get("colliderGroups").and_then(Value::as_array) {
                    for idv in cg_ids {
                        if let Some(id) = idv.as_u64().map(|x| x as usize) {
                            if let Some(cols) = vrm1_groups.get(id) {
                                chain_colliders.extend(cols.iter().cloned());
                            }
                        }
                    }
                }
                let mut joints = Vec::new();
                if let Some(js) = sp.get("joints").and_then(Value::as_array) {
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
                            hit_radius: (j.get("hitRadius").and_then(Value::as_f64).unwrap_or(0.025) as f32).clamp(0.0, 0.25),
                            bone_length,
                            rest_local_dir,
                        });
                    }
                }
                if !joints.is_empty() {
                    chains.push(VrmSpringChain {
                        name,
                        joints,
                        colliders: chain_colliders,
                    });
                }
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
            let joints = expand_chain_from_root(nodes, ni, 0.85, 0.42, Vec3::NEG_Y, 0.38, 0.02, &mut visited);
            if !joints.is_empty() {
                chains.push(VrmSpringChain {
                    name: n.name.clone(),
                    joints,
                    colliders: Vec::new(),
                });
            }
        }
    }

    chains
}

/// Stateful per-actor Verlet tip positions for true frame-to-frame gravity & jump-bounce momentum.
/// Automatically resets cleanly on time rewind/discontinuity (`dt <= 0` or `dt > 0.25`) for 100% determinism.
#[derive(Debug, Clone, Default)]
pub struct VrmSpringRuntime {
    last_t: f32,
    /// Flat per-joint `(prev_tip, cur_tip)` in actor-local space across all chains.
    tips: Vec<(Vec3, Vec3)>,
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
    apply_vrm_spring_bones_stateful(
        chains,
        nodes,
        base_world_mats,
        actor_world_vel,
        t_sec,
        None,
        node_r,
    );
}

struct WorldCollider {
    head: Vec3,
    tail: Option<Vec3>,
    radius: f32,
}

fn push_tip_out_of_colliders(
    tip: Vec3,
    base_pos: Vec3,
    len: f32,
    hit_radius: f32,
    colliders: &[WorldCollider],
) -> Vec3 {
    if colliders.is_empty() {
        return tip;
    }
    let mut cur = tip;
    for col in colliders {
        let closest = if let Some(tail) = col.tail {
            let ab = tail - col.head;
            let ab_sq = ab.length_squared();
            if ab_sq > 1e-6 {
                let t = ((cur - col.head).dot(ab) / ab_sq).clamp(0.0, 1.0);
                col.head + ab * t
            } else {
                col.head
            }
        } else {
            col.head
        };
        let min_r = col.radius + hit_radius;
        let diff = cur - closest;
        let dist = diff.length();
        if dist < min_r {
            let push_n = if dist > 1e-5 {
                diff / dist
            } else {
                let fallback = (base_pos - closest).normalize_or_zero();
                if fallback.length_squared() > 1e-4 { fallback } else { Vec3::Z }
            };
            cur = closest + push_n * min_r;
        }
    }
    let dir = (cur - base_pos).normalize_or_zero();
    if dir.length_squared() > 1e-4 {
        base_pos + dir * len
    } else {
        tip
    }
}

/// Evaluates VRM SpringBone physics with optional stateful per-actor Verlet momentum (`runtime`).
/// When `runtime` is `Some`, real frame-to-frame inertia makes hair bangs, ponytails, and cables
/// visibly fly UP when landing from a hop and whip DOWN on takeoff under true gravity!
pub fn apply_vrm_spring_bones_stateful(
    chains: &[VrmSpringChain],
    nodes: &[GltfNode],
    base_world_mats: &[Mat4],
    actor_world_vel: Vec3,
    t_sec: f32,
    mut runtime: Option<&mut VrmSpringRuntime>,
    node_r: &mut [Quat],
) {
    if chains.is_empty() {
        return;
    }
    let total_joints: usize = chains.iter().map(|c| c.joints.len()).sum();
    let mut use_stateful = false;
    let mut frame_dt = 1.0f32 / 30.0;
    if let Some(rt) = runtime.as_deref_mut() {
        let dt = t_sec - rt.last_t;
        if rt.tips.len() == total_joints && dt > 1e-5 && dt <= 0.25 {
            use_stateful = true;
            frame_dt = dt;
        } else {
            rt.tips.clear();
            rt.tips.resize(total_joints, (Vec3::ZERO, Vec3::ZERO));
        }
        rt.last_t = t_sec;
    }

    const STATELESS_STEPS: usize = 32;
    const STATELESS_DT: f32 = 1.0 / 60.0;
    let start_t = (t_sec - (STATELESS_STEPS as f32) * STATELESS_DT).max(0.0);
    let mut flat_idx = 0usize;

    for (ci, chain) in chains.iter().enumerate() {
        let phase_seed = ci as f32 * 1.37;
        let world_colliders: Vec<WorldCollider> = chain
            .colliders
            .iter()
            .filter_map(|c| {
                let m = base_world_mats.get(c.node_idx)?;
                Some(WorldCollider {
                    head: m.transform_point3(c.offset),
                    tail: c.tail.map(|t| m.transform_point3(t)),
                    radius: c.radius,
                })
            })
            .collect();
        // Track accumulated chain rotation down multi-joint chains (e.g. TailHair, RoboWire)
        // so child joints stay continuous and kink-free instead of using stale base rotations.
        let mut acc_world_delta = Quat::IDENTITY;
        for (ji, joint) in chain.joints.iter().enumerate() {
            let j_slot = flat_idx;
            flat_idx += 1;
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

            let len = joint.bone_length.max(0.05);
            let depth_gain = 1.0 + (ji as f32) * 0.28;
            let walk_speed = actor_world_vel.length().clamp(0.0, 3.2);
            let drag_rate = (joint.drag_force * 14.0).clamp(1.5, 22.0);

            let cur_tip = if use_stateful {
                let rt = runtime.as_deref_mut().expect("checked");
                let (mut prev_tip, mut tip) = rt.tips[j_slot];
                // Sub-step Verlet (4 substeps per frame) with time-constant exponential drag
                let sub_steps = 4usize;
                let sub_dt = frame_dt / (sub_steps as f32);
                let damp = (-drag_rate * sub_dt).exp().clamp(0.55, 0.985);
                for s in 0..sub_steps {
                    let tau = t_sec - frame_dt + (s as f32 + 1.0) * sub_dt;
                    let vel = (tip - prev_tip) * damp;
                    prev_tip = tip;

                    let gust = (tau * 2.0 - ji as f32 * 0.55 + phase_seed).sin() * 0.72
                        + (tau * 3.4 - ji as f32 * 0.35 + phase_seed * 0.6).cos() * 0.28;
                    let wind = Vec3::new(0.85 * gust, 0.22 * gust.abs(), -0.75 * (0.35 + 0.65 * gust.abs())) * depth_gain;

                    let v_clamped = actor_world_vel.clamp_length_max(3.5);
                    let inertia = Vec3::new(-v_clamped.x * 3.8, -v_clamped.y * 7.5, -v_clamped.z * 3.8) * depth_gain;
                    let grav = joint.gravity_dir * (joint.gravity_power * 5.2 + 2.4);
                    let restore = rest_world_dir * (joint.stiffness * 6.8 + 3.2);

                    let next_tip = tip + vel + (restore + grav + inertia + wind) * (sub_dt * sub_dt);
                    let dir = (next_tip - base_pos).normalize_or_zero();
                    let raw_tip = base_pos
                        + if dir.length_squared() > 1e-4 {
                            dir * len
                        } else {
                            rest_world_dir * len
                        };
                    tip = push_tip_out_of_colliders(raw_tip, base_pos, len, joint.hit_radius, &world_colliders);
                }
                rt.tips[j_slot] = (prev_tip, tip);
                tip
            } else {
                let mut prev_tip = base_pos + rest_world_dir * len;
                let mut tip = prev_tip;
                // Matching exponential time-constant damping across stateful & stateless paths
                let damp = (-drag_rate * STATELESS_DT).exp().clamp(0.30, 0.96);
                for step in 0..=STATELESS_STEPS {
                    let tau = start_t + step as f32 * STATELESS_DT;
                    let vel = (tip - prev_tip) * damp;
                    prev_tip = tip;

                    let gust_wave = (tau * 1.75 - ji as f32 * 0.52 + phase_seed).sin() * 0.72
                        + (tau * 2.95 - ji as f32 * 0.35 + phase_seed * 0.6).cos() * 0.28;
                    let wind = Vec3::new(
                        0.58 * gust_wave,
                        0.16 * gust_wave.abs(),
                        -0.68 * (0.40 + 0.60 * gust_wave.abs()),
                    ) * depth_gain;
                    let step_bounce = if walk_speed > 0.08 {
                        Vec3::new(
                            (tau * 3.6 - ji as f32 * 0.4 + phase_seed).cos() * walk_speed * 0.95,
                            (tau * 7.2 - ji as f32 * 0.35).sin() * walk_speed * 1.45,
                            0.0,
                        ) * depth_gain
                    } else {
                        Vec3::ZERO
                    };
                    let vel_clamped = actor_world_vel.clamp_length_max(3.2);
                    let inertia = Vec3::new(
                        -vel_clamped.x * 2.15,
                        -vel_clamped.y * 4.20,
                        -vel_clamped.z * 2.15,
                    ) * depth_gain;
                    let grav = joint.gravity_dir * (joint.gravity_power * 3.4);
                    let restore = rest_world_dir * (joint.stiffness * 3.4);

                    let next_tip = tip
                        + vel
                        + (restore + grav + inertia + wind + step_bounce) * (STATELESS_DT * STATELESS_DT);
                    let dir = (next_tip - base_pos).normalize_or_zero();
                    let raw_tip = base_pos
                        + if dir.length_squared() > 1e-4 {
                            dir * len
                        } else {
                            rest_world_dir * len
                        };
                    tip = push_tip_out_of_colliders(raw_tip, base_pos, len, joint.hit_radius, &world_colliders);
                }
                if let Some(rt) = runtime.as_deref_mut() {
                    rt.tips[j_slot] = (tip, tip);
                }
                tip
            };

            let final_dir = (cur_tip - base_pos).normalize_or_zero();
            if final_dir.length_squared() > 1e-4 {
                let mut delta_world = Quat::from_rotation_arc(rest_world_dir, final_dir);
                // Allow lively 46° per-joint hair/cable bounce while keeping chains kink-free
                let (axis, angle) = delta_world.to_axis_angle();
                if angle > 0.80 {
                    delta_world = Quat::from_axis_angle(axis, 0.80);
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

    #[test]
    fn spring_collider_pushes_hair_outside_head_sphere() {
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
                name: "FrontHair".into(),
                parent: Some(0),
                rest_t: Vec3::new(0.0, 0.0, 0.14),
                rest_r: Quat::IDENTITY,
                rest_s: Vec3::ONE,
                mesh_idx: None,
                skin_idx: None,
            },
            GltfNode {
                name: "FrontHairTip".into(),
                parent: Some(1),
                rest_t: Vec3::new(0.0, -0.15, 0.0),
                rest_r: Quat::IDENTITY,
                rest_s: Vec3::ONE,
                mesh_idx: None,
                skin_idx: None,
            },
        ];
        // Collider sphere centered right behind front hair pushing backward into head:
        // running backward (-Z) would push hair into head unless collider deflects it out!
        let vrm1_json = serde_json::json!({
            "extensions": {
                "VRMC_springBone": {
                    "colliders": [
                        { "node": 0, "shape": { "sphere": { "offset": [0.0, -0.06, 0.02], "radius": 0.14 } } }
                    ],
                    "colliderGroups": [
                        { "colliders": [0] }
                    ],
                    "springs": [{
                        "name": "FrontHair",
                        "colliderGroups": [0],
                        "joints": [
                            { "node": 1, "stiffness": 0.3, "gravityPower": 0.2, "dragForce": 0.2, "hitRadius": 0.03 },
                            { "node": 2, "stiffness": 0.3, "gravityPower": 0.2, "dragForce": 0.2, "hitRadius": 0.03 }
                        ]
                    }]
                }
            }
        });
        let chains = parse_vrm_spring_chains(&nodes, Some(&vrm1_json));
        assert_eq!(chains.len(), 1);
        assert_eq!(chains[0].colliders.len(), 1);

        let base_mats = vec![
            Mat4::from_translation(Vec3::new(0.0, 1.4, 0.0)),
            Mat4::from_translation(Vec3::new(0.0, 1.4, 0.14)),
            Mat4::from_translation(Vec3::new(0.0, 1.25, 0.14)),
        ];
        let mut r = vec![Quat::IDENTITY; 3];
        // Moving backward -Z pushes tip toward head sphere at z=0.02 -> collider keeps tip in front (+Z)
        apply_vrm_spring_bones(&chains, &nodes, &base_mats, Vec3::new(0.0, 0.0, -2.5), 0.5, &mut r);
        let tip_dir = r[1] * Vec3::NEG_Y;
        let tip_world = Vec3::new(0.0, 1.4, 0.14) + tip_dir * 0.15;
        let col_center = Vec3::new(0.0, 1.34, 0.02);
        let dist = tip_world.distance(col_center);
        assert!(dist >= 0.14, "hair tip penetrated head sphere collider: dist={dist:.4}");
    }
}
