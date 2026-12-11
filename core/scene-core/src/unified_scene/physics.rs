//! Jolt world/character/ragdoll stepping and XPBD cloth integration.
use super::prelude::*;
use super::*;

impl UnifiedScene {
    /// Enables the pure-Rust JoltPhysics world with a static ground plane at `ground_y`
    /// and a capsule `JoltCharacterVirtual` sized to the current scene height.
    pub fn enable_jolt_ground_physics(&mut self, ground_y: f32) {
        let mut world = JoltPhysicsSystem::new();
        world.add_body(BodyCreationSettings::static_plane(
            "ground_plane",
            Vec3::Y,
            ground_y,
        ));
        let mut max_z = 1.7f32;
        for ent in self.entities.values() {
            max_z = max_z.max(ent.bounds.1[2] as f32);
        }
        let half_h = (max_z * 0.35).clamp(0.25, 0.75);
        let rad = (max_z * 0.14).clamp(0.15, 0.35);
        let start_y = ground_y + half_h + rad + 0.15;
        let ch = JoltCharacterVirtual::new(
            self.object_id.clone(),
            Vec3::new(0.0, start_y, 0.0),
            half_h,
            rad,
        );
        self.jolt_world = Some(world);
        self.jolt_character = Some(ch);
        self.jolt_ground_y = Some(ground_y);
        self.jolt_origin_xz = [0.0, 0.0];
        if let Some(ref mut sim) = self.motion {
            sim.enable_jolt_physics(ground_y);
        }
    }

    /// Steps the attached JoltPhysics world & virtual character controller forward by `steps` fixed steps (`dt`).
    /// Returns `(ground_state, foot_y, contact_count)`.
    pub fn step_jolt_physics(
        &mut self,
        steps: usize,
        dt: f32,
        desired_horizontal_vel: Vec3,
    ) -> Result<(GroundState, f32, usize), String> {
        let world = self.jolt_world.as_mut().ok_or_else(|| {
            "[CHECK] step_jolt_physics: call enable_jolt_ground_physics first".to_string()
        })?;
        for _ in 0..steps.max(1) {
            world.step_fixed(dt);
            if let Some(ref mut ch) = self.jolt_character {
                ch.update(dt, desired_horizontal_vel, world);
            }
        }
        let contacts = world.contact_count();
        let (gs, fy) = self
            .jolt_character
            .as_ref()
            .map(|c| (c.ground_state, c.foot_y()))
            .unwrap_or((GroundState::InAir, 0.0));
        self.depsgraph.mark_pose_dirty();
        self.datablocks.invalidate_frames();
        Ok((gs, fy, contacts))
    }

    /// Activates an articulated pure-Rust `JoltRagdoll` bound to the active `RigSystem` skeleton
    /// inside `jolt_world` (`MVC §2.4`). Returns the number of dynamic ragdoll bone bodies created.
    pub fn enable_jolt_ragdoll(&mut self) -> Result<usize, String> {
        let ground_y = self.jolt_ground_y.unwrap_or(0.0);
        // Reset cleanly onto a fresh Jolt world with ground plane so repeated toggles are deterministic.
        self.enable_jolt_ground_physics(ground_y);
        let rig = self
            .rig
            .as_ref()
            .ok_or_else(|| "[CHECK] enable_jolt_ragdoll: no RigSystem attached".to_string())?;
        let poses = rig.evaluate()?;
        let world = self
            .jolt_world
            .as_mut()
            .ok_or_else(|| "[CHECK] enable_jolt_ragdoll: jolt_world unavailable".to_string())?;

        let to_yup = |v: Vec3| -> Vec3 {
            Vec3::from_array(z_up_to_y_up(geometry::core::math::Vec3::new(
                v.x as f64, v.y as f64, v.z as f64,
            )))
        };

        // Include primary articulated body chain (skip micro eye/jaw bones for stable capsule solver)
        let mut bone_specs: Vec<(String, Option<String>, Vec3, Vec3, f32)> = Vec::new();
        for (name, bone) in &rig.skeleton.bones {
            if matches!(name.as_str(), "eye_l" | "eye_r" | "jaw") {
                continue;
            }
            let (head_z, tail_z) = poses
                .get(name)
                .map(|p| (p.world_head, p.world_tail))
                .unwrap_or((bone.head, bone.tail));
            let mass = match name.as_str() {
                "pelvis" | "chest" => 12.0,
                "spine" => 10.0,
                "head" => 4.5,
                "thigh_l" | "thigh_r" => 7.0,
                "shin_l" | "shin_r" => 4.5,
                _ => 2.5,
            };
            bone_specs.push((
                name.clone(),
                bone.parent.clone(),
                to_yup(head_z),
                to_yup(tail_z),
                mass,
            ));
        }
        let ragdoll = JoltRagdoll::create_from_bones(world, &bone_specs);
        let mut rest_rots = BTreeMap::new();
        for (bname, &bid) in &ragdoll.bone_bodies {
            if let Some(body) = world.bodies.get_mut(&bid) {
                rest_rots.insert(bname.clone(), body.rotation);
                // Small lateral/forward tip impulse on upper body so ragdoll naturally collapses instead of balancing vertically.
                if matches!(bname.as_str(), "chest" | "head" | "spine") {
                    body.linear_velocity = Vec3::new(0.45, 0.0, 0.65);
                    body.angular_velocity = Vec3::new(0.8, 0.25, -0.5);
                }
            }
        }
        let count = ragdoll.bone_bodies.len();
        self.jolt_ragdoll_rest_rots = rest_rots;
        self.jolt_ragdoll = Some(ragdoll);
        self.depsgraph.mark_pose_dirty();
        self.datablocks.invalidate_frames();
        Ok(count)
    }

    /// Disables the active `JoltRagdoll` and restores normal animated character controller control.
    pub fn disable_jolt_ragdoll(&mut self) {
        let ground_y = self.jolt_ground_y.unwrap_or(0.0);
        self.jolt_ragdoll = None;
        self.jolt_ragdoll_rest_rots.clear();
        self.enable_jolt_ground_physics(ground_y);
        self.depsgraph.mark_pose_dirty();
        self.datablocks.invalidate_frames();
    }

    /// Evaluates smooth interpolated additive per-bone keyframe overrides (`MVC §2.7`) at `time_s`.
    pub fn sample_bone_keyframe_overrides(
        &self,
        time_s: f32,
    ) -> BTreeMap<String, (Vec3, glam::Quat)> {
        let mut out = BTreeMap::new();
        if self.bone_keyframes.is_empty() {
            return out;
        }
        let mut grouped: BTreeMap<&str, Vec<&BoneKeyframe>> = BTreeMap::new();
        for kf in &self.bone_keyframes {
            grouped.entry(kf.bone.as_str()).or_default().push(kf);
        }
        for (bone, mut keys) in grouped {
            keys.sort_by(|a, b| {
                a.time_s
                    .partial_cmp(&b.time_s)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let eval_kf = |k: &BoneKeyframe| -> (Vec3, Vec3) {
                (
                    k.position_offset
                        .map(Vec3::from_array)
                        .unwrap_or(Vec3::ZERO),
                    Vec3::from_array(k.rotation_deg),
                )
            };
            let (pos_off, rot_deg) = if keys.len() == 1 || time_s <= keys[0].time_s {
                eval_kf(keys[0])
            } else if time_s >= keys[keys.len() - 1].time_s {
                eval_kf(keys[keys.len() - 1])
            } else {
                let mut pair = (keys[0], keys[1]);
                for w in keys.windows(2) {
                    if time_s >= w[0].time_s && time_s <= w[1].time_s {
                        pair = (w[0], w[1]);
                        break;
                    }
                }
                let span = (pair.1.time_s - pair.0.time_s).max(1e-5);
                let u = ((time_s - pair.0.time_s) / span).clamp(0.0, 1.0);
                let ease_name = pair.1.ease.as_deref().unwrap_or("in_out_sine");
                let alpha = motion::eval_ease(Some(ease_name), None, u);
                let (p0, r0) = eval_kf(pair.0);
                let (p1, r1) = eval_kf(pair.1);
                (p0.lerp(p1, alpha), r0.lerp(r1, alpha))
            };
            let q = glam::Quat::from_euler(
                glam::EulerRot::XYZ,
                rot_deg.x.to_radians(),
                rot_deg.y.to_radians(),
                rot_deg.z.to_radians(),
            );
            out.insert(bone.to_string(), (pos_off, q));
        }
        out
    }

    /// Attaches a Forma clothing entity (`cloak`, `shirt`, `skirt`, etc.) to `motion-core::XpbdSoftBody`
    /// and emits a portable [`ClothBindingSpec`] for Studio's `tinyNeDO` WebGPU adapter.
    /// Vertices within the top `pin_top_fraction` of Z-height are pinned to `parent_bone`.
    pub fn attach_cloth_entity(
        &mut self,
        entity_id: &str,
        parent_bone: &str,
        pin_top_fraction: f32,
    ) -> Result<ClothBindingSpec, String> {
        let forma_part = self
            .entities
            .get(entity_id)
            .ok_or_else(|| format!("[CHECK] attach_cloth_entity: unknown entity '{entity_id}'"))?
            .forma_part
            .clone();
        let poly = self.session.get_poly_part(&forma_part)?;
        let (mn, mx) = poly_bbox(&poly);
        let z_span = (mx[2] - mn[2]).max(1e-4);
        let z_thresh = mx[2] - z_span * (pin_top_fraction.clamp(0.05, 0.5) as f64);
        let mut pinned: Vec<usize> = poly
            .verts
            .iter()
            .enumerate()
            .filter_map(|(i, v)| if v.z >= z_thresh { Some(i) } else { None })
            .collect();
        if pinned.is_empty() && !poly.verts.is_empty() {
            pinned.push(0);
        }
        // Forma meshes are Z-up -> gravity in Forma mesh space acts along -Z.
        let cfg = XpbdSoftBodyConfig {
            gravity: [0.0, 0.0, -9.81],
            substeps: 4,
            ground_y: -1e4,
            ..XpbdSoftBodyConfig::default()
        };
        let sb = XpbdSoftBody::from_forma_mesh(&poly, &pinned, cfg);
        let rest_positions_yup: Vec<[f32; 3]> =
            poly.verts.iter().map(|&v| z_up_to_y_up(v)).collect();
        let mut indices: Vec<u32> = Vec::with_capacity(poly.faces.len() * 6);
        for fi in 0..poly.faces.len() {
            for [a, b, c] in poly.triangulate_face(fi) {
                indices.push(a as u32);
                indices.push(b as u32);
                indices.push(c as u32);
            }
        }
        let spec = ClothBindingSpec {
            entity_id: entity_id.to_string(),
            parent_bone: parent_bone.to_string(),
            pinned_vertices: pinned,
            gravity: [0.0, -9.81, 0.0],
            damping: 0.985,
            stiffness: 0.85,
            rest_positions_yup,
            indices,
        };
        self.cloth_bindings
            .insert(entity_id.to_string(), spec.clone());
        self.active_cloths.insert(entity_id.to_string(), sb);
        self.last_cloth_time_s = -1.0;
        self.depsgraph.mark_pose_dirty();
        self.datablocks.invalidate_frames();
        Ok(spec)
    }

    /// Derives Forma Z-up sphere colliders along active character bones (delegated to `rig-core`).
    pub fn compute_body_sphere_colliders(
        poses: &BTreeMap<String, BoneWorldPose>,
    ) -> Vec<XpbdSphereCollider> {
        rigging::compute_body_sphere_colliders_zup(poses)
            .into_iter()
            .map(|c| XpbdSphereCollider {
                center: c.center,
                radius: c.radius,
            })
            .collect()
    }

    /// Derives Studio Y-up collision capsules along evaluated bones (delegated to `rig-core`).
    pub fn compute_body_capsules_yup(
        poses: &BTreeMap<String, BoneWorldPose>,
    ) -> Vec<BodyCapsuleSummary> {
        rigging::compute_body_capsules_yup(poses)
            .into_iter()
            .map(|c| BodyCapsuleSummary {
                a: c.a,
                b: c.b,
                radius: c.radius,
            })
            .collect()
    }

    /// Steps all attached XPBD cloth entities for `steps` fixed steps (`dt`), tracking their pinned
    /// parent-bone displacement at `time_s`, colliding against live body bone spheres, and resetting
    /// deterministically when scrubbing backward in time.
    pub fn step_cloth(&mut self, time_s: f32, steps: usize, dt: f32) -> Result<f32, String> {
        if self.active_cloths.is_empty() {
            return Ok(0.0);
        }
        let reset_needed = time_s <= 1e-4
            || self.last_cloth_time_s < 0.0
            || time_s + 1e-4 < self.last_cloth_time_s
            || (time_s - self.last_cloth_time_s) > 0.25;
        let frame = self.evaluate_at(time_s)?;
        let rest_poses = self
            .rig
            .as_ref()
            .map(|r| r.evaluate())
            .transpose()?
            .unwrap_or_default();
        let colliders = Self::compute_body_sphere_colliders(&frame.poses);

        let mut max_disp = 0.0f32;
        let ids: Vec<String> = self.active_cloths.keys().cloned().collect();
        for id in ids {
            let Some(spec) = self.cloth_bindings.get(&id).cloned() else {
                continue;
            };
            let delta = match (
                frame.poses.get(&spec.parent_bone),
                rest_poses.get(&spec.parent_bone),
            ) {
                (Some(cur), Some(rest)) => cur.world_head - rest.world_head,
                _ => Vec3::ZERO,
            };
            let Some(forma_part) = self.entities.get(&id).map(|e| e.forma_part.clone()) else {
                continue;
            };
            let poly = self.session.get_poly_part(&forma_part)?;
            let Some(sb) = self.active_cloths.get_mut(&id) else {
                continue;
            };
            if reset_needed {
                for (i, v) in poly.verts.iter().enumerate() {
                    if i < sb.positions.len() {
                        let p = [
                            v.x as f32 + delta.x,
                            v.y as f32 + delta.y,
                            v.z as f32 + delta.z,
                        ];
                        sb.positions[i] = p;
                        sb.prev_positions[i] = p;
                    }
                    if i < sb.velocities.len() {
                        sb.velocities[i] = [0.0, 0.0, 0.0];
                    }
                }
            }
            // Sync pinned vertices with parent bone displacement in Forma Z-up space.
            for &pi in &spec.pinned_vertices {
                if pi < poly.verts.len() && pi < sb.positions.len() {
                    let base = poly.verts[pi];
                    let target = [
                        base.x as f32 + delta.x,
                        base.y as f32 + delta.y,
                        base.z as f32 + delta.z,
                    ];
                    sb.positions[pi] = target;
                    sb.prev_positions[pi] = target;
                    if pi < sb.velocities.len() {
                        sb.velocities[pi] = [0.0, 0.0, 0.0];
                    }
                }
            }
            for _ in 0..steps.max(1) {
                sb.step(dt, &colliders);
            }
            for (i, &p) in sb.positions.iter().enumerate() {
                if i < poly.verts.len() {
                    let b = poly.verts[i];
                    let d = ((p[0] - b.x as f32).powi(2)
                        + (p[1] - b.y as f32).powi(2)
                        + (p[2] - b.z as f32).powi(2))
                    .sqrt();
                    if d > max_disp {
                        max_disp = d;
                    }
                }
            }
        }
        self.last_cloth_time_s = time_s;
        self.depsgraph.mark_pose_dirty();
        self.datablocks.invalidate_frames();
        Ok(max_disp)
    }
}
