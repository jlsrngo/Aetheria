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
        // K-SIM1: gather passive rigid-body mesh triangles + posed non-cloth entity
        // colliders in Forma Z-up space and index once in a `parry3d` TriMesh BVH.
        let mut passive_tris: Vec<[[f32; 3]; 3]> = Vec::new();
        for (pid, rb) in &self.rigid_bodies {
            if rb.kind != super::types::RigidBodyKind::Passive || self.active_cloths.contains_key(pid) {
                continue;
            }
            let Ok(ppoly) = self.effective_poly_part(pid) else {
                continue;
            };
            let delta_zup = if let Some(ref world) = self.jolt_world {
                if let Some(body) = world.body(rb.body_id) {
                    let dy = body.position - rb.init_position;
                    [dy.x, -dy.z, dy.y]
                } else {
                    [0.0; 3]
                }
            } else {
                [0.0; 3]
            };
            for fi in 0..ppoly.faces.len() {
                for [a, b, c] in ppoly.triangulate_face(fi) {
                    let va = ppoly.verts[a];
                    let vb = ppoly.verts[b];
                    let vc = ppoly.verts[c];
                    passive_tris.push([
                        [va.x as f32 + delta_zup[0], va.y as f32 + delta_zup[1], va.z as f32 + delta_zup[2]],
                        [vb.x as f32 + delta_zup[0], vb.y as f32 + delta_zup[1], vb.z as f32 + delta_zup[2]],
                        [vc.x as f32 + delta_zup[0], vc.y as f32 + delta_zup[1], vc.z as f32 + delta_zup[2]],
                    ]);
                }
            }
        }
        let cloth_bvh = motion::MeshBvhCollider::from_triangles(&passive_tris);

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
                if let Some(ref bvh) = cloth_bvh {
                    sb.collide_mesh_bvh(bvh, 0.015, 0.3);
                }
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

    // --- K-SIM20 unified point caches ---

    /// Registers (or replaces) a named point cache on the scene.
    pub fn add_point_cache(&mut self, name: &str, cache: motion::PointCache) -> Result<(), String> {
        if self.point_caches.get(name).is_some() {
            self.point_caches.caches.insert(name.to_string(), cache);
            return Ok(());
        }
        self.point_caches.add(name, cache)
    }

    pub fn point_cache(&self, name: &str) -> Option<&motion::PointCache> {
        self.point_caches.get(name)
    }

    /// Drops cached frames >= `frame` in one cache (Blender invalidate).
    pub fn invalidate_point_cache_from(&mut self, name: &str, frame: i32) -> Result<(), String> {
        let cache = self
            .point_caches
            .get_mut(name)
            .ok_or_else(|| format!("[CHECK] unknown point cache '{name}'"))?;
        cache.invalidate_from_frame(frame);
        self.datablocks.invalidate_frames();
        Ok(())
    }

    /// Bakes an attached cloth entity into a named point cache (entity id)
    /// at `fps`, recording positions each frame deterministically from rest
    /// at `start_frame`. Returns frames baked.
    pub fn bake_cloth_point_cache(
        &mut self,
        entity_id: &str,
        start_frame: i32,
        end_frame: i32,
        fps: f32,
    ) -> Result<usize, String> {
        if !self.active_cloths.contains_key(entity_id) {
            return Err(format!("[CHECK] bake_cloth_point_cache: entity '{entity_id}' has no attached cloth"));
        }
        if !fps.is_finite() || fps <= 0.0 {
            return Err(format!("[CHECK] bake_cloth_point_cache fps {fps} invalid"));
        }
        let mut cache = motion::PointCache::new(start_frame, end_frame)?;
        // Deterministic reset at the bake start time, then record per frame.
        self.last_cloth_time_s = -1.0;
        let dt = 1.0 / fps;
        for frame in start_frame..=end_frame {
            let t = frame as f32 * dt;
            self.step_cloth(t, 1, dt)?;
            let sb = self.active_cloths.get(entity_id).expect("cloth present");
            let mut positions = Vec::with_capacity(sb.positions.len() * 3);
            for p in &sb.positions {
                positions.extend_from_slice(p);
            }
            cache.record(
                motion::PointCacheFrame::new(frame, t)
                    .with_series("cloth.positions", positions)
                    .with_series("meta.fps", vec![fps]),
            )?;
        }
        self.point_caches.caches.insert(entity_id.to_string(), cache);
        Ok((end_frame - start_frame + 1).max(0) as usize)
    }

    // --- K-SIM8/K-SIM9 rigid bodies & constraints ---

    fn ensure_jolt_world(&mut self) {
        if self.jolt_world.is_none() {
            if let Some(gy) = self.jolt_ground_y {
                self.enable_jolt_ground_physics(gy);
            } else {
                self.jolt_world = Some(motion::JoltPhysicsSystem::new());
            }
        }
    }

    /// Attaches a Jolt rigid body to an entity. Shape sized from the
    /// entity's Forma bounds (Y-up converted); ConvexHull/Compound use the
    /// evaluated Forma mesh triangles.
    pub fn attach_rigid_body_entity(
        &mut self,
        entity_id: &str,
        kind: super::types::RigidBodyKind,
        shape_kind: super::types::RigidShapeKind,
        mass: f32,
        friction: f32,
        restitution: f32,
    ) -> Result<motion::JoltBodyId, String> {
        use super::types::{RigidBodyKind, RigidShapeKind};
        let ent = self
            .entities
            .get(entity_id)
            .ok_or_else(|| format!("[CHECK] attach_rigid_body_entity: unknown entity '{entity_id}'"))?
            .clone();
        self.ensure_jolt_world();
        let poly = self.session.get_poly_part(&ent.forma_part)?;
        let (bmin, bmax) = (ent.bounds.0, ent.bounds.1);
        let center_zup = Vec3::new(
            ((bmin[0] + bmax[0]) * 0.5) as f32,
            ((bmin[1] + bmax[1]) * 0.5) as f32,
            ((bmin[2] + bmax[2]) * 0.5) as f32,
        );
        let extents = Vec3::new(
            (bmax[0] - bmin[0]).abs() as f32,
            (bmax[2] - bmin[2]).abs() as f32,
            (bmax[1] - bmin[1]).abs() as f32,
        )
        .max(Vec3::splat(0.01));
        let center = Vec3::from_array(z_up_to_y_up(geometry::core::math::Vec3::new(
            center_zup.x as f64,
            center_zup.y as f64,
            center_zup.z as f64,
        )));
        let to_yup_pt = |v: geometry::core::math::Vec3| -> Vec3 {
            let a = z_up_to_y_up(v);
            Vec3::new(a[0], a[1], a[2])
        };
        let shape: motion::JoltShape = match shape_kind {
            RigidShapeKind::Box => motion::JoltShape::Box { half_extents: extents * 0.5 },
            RigidShapeKind::Sphere => motion::JoltShape::Sphere { radius: extents.length() * 0.5 },
            RigidShapeKind::Capsule => motion::JoltShape::Capsule {
                half_height: (extents.y * 0.5).max(0.01),
                radius: extents.x.max(extents.z) * 0.5,
            },
            RigidShapeKind::Cylinder => motion::JoltShape::Cylinder {
                half_height: extents.y * 0.5,
                radius: extents.x.max(extents.z) * 0.5,
            },
            RigidShapeKind::Cone => motion::JoltShape::Cone {
                half_height: extents.y * 0.5,
                radius: extents.x.max(extents.z) * 0.5,
            },
            RigidShapeKind::ConvexHull => {
                let points: Vec<Vec3> = poly.verts.iter().map(|&v| to_yup_pt(v) - center).collect();
                let mut faces = Vec::new();
                for fi in 0..poly.faces.len() {
                    for tri in poly.triangulate_face(fi) {
                        faces.push([tri[0] as u32, tri[1] as u32, tri[2] as u32]);
                    }
                }
                motion::JoltShape::convex_hull_from_points(points, faces)
            }
            RigidShapeKind::Compound => {
                let hulls = motion::JoltShape::convex_decompose(&poly, 8);
                let children = hulls
                    .into_iter()
                    .map(|h| {
                        let (mn, mx) = h.world_aabb(Vec3::ZERO, glam::Quat::IDENTITY);
                        let c = (mn + mx) * 0.5;
                        // Recenter hull points on the child center.
                        let recentered = match &h {
                            motion::JoltShape::ConvexHull { points, faces, .. } => {
                                let pts: Vec<Vec3> =
                                    points.iter().map(|p| to_yup_pt(geometry::core::math::Vec3::new(p.x as f64, p.y as f64, p.z as f64)) - c).collect();
                                motion::JoltShape::convex_hull_from_points(pts, faces.clone())
                            }
                            other => other.clone(),
                        };
                        motion::CompoundChild {
                            position: c,
                            rotation: glam::Quat::IDENTITY,
                            shape: Box::new(recentered),
                        }
                    })
                    .collect();
                motion::JoltShape::Compound { children }
            }
        };
        let motion_type = match kind {
            RigidBodyKind::Active => motion::MotionType::Dynamic,
            RigidBodyKind::Passive => motion::MotionType::Static,
            RigidBodyKind::Kinematic => motion::MotionType::Kinematic,
        };
        let mut settings = motion::BodyCreationSettings::dynamic_shape(entity_id, shape, center, mass.max(1e-3));
        settings.motion_type = motion_type;
        settings.layer = if motion_type == motion::MotionType::Static {
            motion::BroadPhaseLayer::NonMoving
        } else {
            motion::BroadPhaseLayer::Moving
        };
        if motion_type != motion::MotionType::Dynamic {
            settings.mass = 0.0;
        }
        settings.friction = friction;
        settings.restitution = restitution;
        let body_id = self
            .jolt_world
            .as_mut()
            .expect("world ensured")
            .add_body(settings);
        self.rigid_bodies.insert(
            entity_id.to_string(),
            super::types::RigidBodyComponent {
                entity_id: entity_id.to_string(),
                body_id,
                kind,
                init_position: center,
                init_rotation: glam::Quat::IDENTITY,
            },
        );
        self.datablocks.invalidate_frames();
        Ok(body_id)
    }

    /// Adds a Jolt constraint to the scene world (K-SIM9 wiring).
    pub fn add_rigid_constraint(&mut self, c: motion::JoltConstraint) -> Result<(), String> {
        self.ensure_jolt_world();
        self.jolt_world.as_mut().expect("world").add_constraint(c);
        Ok(())
    }

    /// K-SIM9 Connect: chains the given entities' rigid bodies with Point constraints.
    pub fn connect_rigid_chain(&mut self, entity_ids: &[&str]) -> Result<usize, String> {
        self.ensure_jolt_world();
        let mut ids = Vec::with_capacity(entity_ids.len());
        for &eid in entity_ids {
            let comp = self
                .rigid_bodies
                .get(eid)
                .ok_or_else(|| format!("[CHECK] connect_rigid_chain: '{eid}' has no rigid body"))?;
            ids.push(comp.body_id);
        }
        let n = self
            .jolt_world
            .as_mut()
            .expect("world")
            .connect_chain(&ids)?;
        self.datablocks.invalidate_frames();
        Ok(n)
    }

    /// Steps the Jolt world (rigid bodies + ragdoll/character if enabled
    /// separately via `step_jolt_physics`) and records timeline snapshots for scrubbing (`MOT-03`).
    pub fn step_rigid_bodies(&mut self, dt: f32) -> Result<usize, String> {
        self.ensure_jolt_world();
        let world = self.jolt_world.as_mut().expect("world");
        if world.snapshots.is_empty() && world.sim_time_s == 0.0 {
            world.record_snapshot(0, 0.0);
        }
        let _ = world.update(dt);
        let frame_i = (world.sim_time_s * 30.0).round().max(1.0) as i32;
        world.record_snapshot(frame_i, world.sim_time_s);
        let contacts = world.last_contacts.len();
        self.depsgraph.mark_pose_dirty();
        self.datablocks.invalidate_frames();
        Ok(contacts)
    }

    /// Scrubs rigid bodies cleanly to cached/stepped state at `time_s` (`MOT-03`).
    pub fn restore_rigid_bodies_at_time(&mut self, time_s: f32) -> bool {
        let Some(world) = self.jolt_world.as_mut() else {
            return false;
        };
        let Some(frame) = world.snapshot_at_time(time_s).map(|s| s.frame) else {
            return false;
        };
        let ok = world.restore_snapshot(frame);
        if ok {
            self.depsgraph.mark_pose_dirty();
            self.datablocks.invalidate_frames();
        }
        ok
    }

    /// K-SIM8 kinematic drive: sets a Kinematic body's transform directly.
    pub fn set_rigid_kinematic_transform(
        &mut self,
        entity_id: &str,
        position: Vec3,
        rotation: glam::Quat,
    ) -> Result<(), String> {
        let comp = self
            .rigid_bodies
            .get(entity_id)
            .ok_or_else(|| format!("[CHECK] set_rigid_kinematic_transform: '{entity_id}' has no rigid body"))?
            .clone();
        if comp.kind != super::types::RigidBodyKind::Kinematic {
            return Err(format!("[CHECK] set_rigid_kinematic_transform: '{entity_id}' is not Kinematic"));
        }
        let world = self.jolt_world.as_mut().ok_or("[CHECK] no jolt world")?;
        if let Some(b) = world.bodies.get_mut(&comp.body_id) {
            b.position = position;
            b.rotation = rotation.normalize();
            b.sleeping = false;
        }
        Ok(())
    }

    /// K-SIM8 Bake to Keyframes: steps the world recording this entity's
    /// body transform per frame into a registered ActionClip.
    pub fn bake_rigid_body_to_keyframes(
        &mut self,
        entity_id: &str,
        frames: u32,
        fps: f32,
    ) -> Result<String, String> {
        use std::collections::BTreeMap as Map;
        if !fps.is_finite() || fps <= 0.0 {
            return Err(format!("[CHECK] bake_rigid_body_to_keyframes fps {fps} invalid"));
        }
        let comp = self
            .rigid_bodies
            .get(entity_id)
            .ok_or_else(|| format!("[CHECK] bake_rigid_body_to_keyframes: '{entity_id}' has no rigid body"))?
            .clone();
        self.ensure_jolt_world();
        let dt = 1.0 / fps;
        let mut rot_series: Map<String, Vec<(f32, glam::Quat)>> = Map::new();
        let mut channels: Map<String, Vec<(f32, f32)>> = Map::new();
        let mut rots = Vec::new();
        let mut px = Vec::new();
        let mut py = Vec::new();
        let mut pz = Vec::new();
        for f in 0..frames.max(2) {
            if f > 0 {
                self.jolt_world.as_mut().expect("world").update(dt);
            }
            let t = f as f32 * dt;
            self.jolt_world
                .as_mut()
                .expect("world")
                .record_snapshot(f as i32, t);
            let (pos, rot) = {
                let b = self
                    .jolt_world
                    .as_ref()
                    .expect("world")
                    .bodies
                    .get(&comp.body_id)
                    .ok_or("[CHECK] rigid body vanished during bake")?;
                (b.position, b.rotation)
            };
            rots.push((t, rot));
            px.push((t, pos.x));
            py.push((t, pos.y));
            pz.push((t, pos.z));
        }
        rot_series.insert(entity_id.to_string(), rots);
        channels.insert(format!("{entity_id}/pos.x"), px);
        channels.insert(format!("{entity_id}/pos.y"), py);
        channels.insert(format!("{entity_id}/pos.z"), pz);
        let clip_id = format!("rigid_bake_{entity_id}");
        let clip = motion::bake_physics_to_action(clip_id.clone(), format!("Rigid bake {entity_id}"), fps, &rot_series, &channels, 0.01, 0.001)?;
        self.register_action(clip)?;
        Ok(clip_id)
    }

    /// K-SIM9: fractures an entity into Voronoi rigid fragments glued by
    /// breakable Fixed constraints. `sites` are in Forma mesh space.
    /// Returns fragment body ids (also registered under `{entity}#frag{i}`).
    pub fn fracture_entity_rigid(
        &mut self,
        entity_id: &str,
        sites: &[[f32; 3]],
        inner_mat_id: Option<u16>,
        glue_break_threshold: f32,
        mass: f32,
    ) -> Result<Vec<motion::JoltBodyId>, String> {
        let ent = self
            .entities
            .get(entity_id)
            .ok_or_else(|| format!("[CHECK] fracture_entity_rigid: unknown entity '{entity_id}'"))?
            .clone();
        self.ensure_jolt_world();
        let poly = self.session.get_poly_part(&ent.forma_part)?;
        let result = motion::voronoi_fracture(&poly, sites, inner_mat_id)?;
        // Remove the entity's own rigid body if present (replaced by fragments).
        if let Some(comp) = self.rigid_bodies.remove(entity_id) {
            if let Some(world) = &mut self.jolt_world {
                world.bodies.remove(&comp.body_id);
            }
        }
        let to_yup = |v: geometry::core::math::Vec3| -> Vec3 {
            let a = z_up_to_y_up(v);
            Vec3::new(a[0], a[1], a[2])
        };
        let mut ids = Vec::new();
        for (fi, frag) in result.fragments.iter().enumerate() {
            if frag.verts.is_empty() {
                continue;
            }
            let centroid_zup = frag.verts.iter().fold(geometry::core::math::Vec3::ZERO, |acc, v| acc + *v)
                / frag.verts.len() as f64;
            let center = to_yup(centroid_zup);
            let points: Vec<Vec3> = frag.verts.iter().map(|&v| to_yup(v) - center).collect();
            let faces: Vec<[u32; 3]> = frag
                .faces
                .iter()
                .map(|f| {
                    let mut idx: Vec<u32> = f.verts.iter().map(|&i| i as u32).collect();
                    idx.resize(3, idx[0]);
                    [idx[0], idx[1], idx[2]]
                })
                .collect();
            let shape = motion::JoltShape::convex_hull_from_points(points, faces);
            let mut settings = motion::BodyCreationSettings::dynamic_shape(
                format!("{entity_id}#frag{fi}"),
                shape,
                center,
                mass.max(1e-3),
            );
            settings.motion_type = motion::MotionType::Dynamic;
            let body_id = self.jolt_world.as_mut().expect("world").add_body(settings);
            self.rigid_bodies.insert(
                format!("{entity_id}#frag{fi}"),
                super::types::RigidBodyComponent {
                    entity_id: format!("{entity_id}#frag{fi}"),
                    body_id,
                    kind: super::types::RigidBodyKind::Active,
                    init_position: center,
                    init_rotation: glam::Quat::IDENTITY,
                },
            );
            ids.push(body_id);
        }
        let glued = motion::glue_fragments(
            self.jolt_world.as_mut().expect("world"),
            &ids,
            &result.adjacency,
            glue_break_threshold,
        );
        let _ = glued;
        self.datablocks.invalidate_frames();
        Ok(ids)
    }

    // --- K-SIM15 Geometry Nodes wiring ---

    /// Attaches a Geometry Nodes graph to an entity's modifier stack
    /// (graphs apply in attach order during evaluation).
    pub fn attach_geometry_node_graph(
        &mut self,
        entity_id: &str,
        graph: geometry::nodes::GeometryNodeGraph,
    ) -> Result<usize, String> {
        if !self.entities.contains_key(entity_id) {
            return Err(format!("[CHECK] attach_geometry_node_graph: unknown entity '{entity_id}'"));
        }
        if !graph.nodes.contains_key(&graph.output_node) {
            return Err(format!(
                "[CHECK] attach_geometry_node_graph: output node '{}' missing from graph",
                graph.output_node
            ));
        }
        let stack = self.geo_node_graphs.entry(entity_id.to_string()).or_default();
        stack.push(graph);
        let n = stack.len();
        self.datablocks.invalidate_frames();
        Ok(n)
    }

    pub fn geo_node_graph_count(&self, entity_id: &str) -> usize {
        self.geo_node_graphs.get(entity_id).map(|v| v.len()).unwrap_or(0)
    }

    pub fn clear_geometry_node_graphs(&mut self, entity_id: &str) -> Result<usize, String> {
        let removed = self
            .geo_node_graphs
            .remove(entity_id)
            .map(|v| v.len())
            .ok_or_else(|| format!("[CHECK] clear_geometry_node_graphs: '{entity_id}' has no graphs"))?;
        self.datablocks.invalidate_frames();
        Ok(removed)
    }

    /// Evaluates the entity's GeoNodes stack over `base` (Forma space)
    /// at scene time `time_s` (SceneTime field context). The base mesh
    /// is bound under both `"input"` and the entity id external keys.
    pub fn evaluate_geo_node_stack(
        &self,
        entity_id: &str,
        base: &geometry::core::PolyMesh,
        time_s: f32,
    ) -> Result<geometry::core::PolyMesh, String> {
        let stack = self
            .geo_node_graphs
            .get(entity_id)
            .ok_or_else(|| format!("[CHECK] evaluate_geo_node_stack: '{entity_id}' has no graphs"))?;
        let mut ext: std::collections::BTreeMap<String, geometry::core::PolyMesh> =
            std::collections::BTreeMap::new();
        ext.insert("input".to_string(), base.clone());
        ext.insert(entity_id.to_string(), base.clone());
        let mut current = base.clone();
        for graph in stack {
            current = graph.evaluate_mesh_with_time(&ext, time_s as f64)?;
            ext.insert("input".to_string(), current.clone());
            ext.insert(entity_id.to_string(), current.clone());
        }
        Ok(current)
    }

    // --- K-SIM4 hair dynamics wiring ---

    /// Emits a hair system from an entity's evaluated Forma surface
    /// (Y-up converted) and registers its dynamics params.
    pub fn attach_hair_system(
        &mut self,
        entity_id: &str,
        spec: motion::HairEmitterSpec,
        params: motion::HairSimParams,
    ) -> Result<usize, String> {
        if self.hair_systems.contains_key(entity_id) {
            return Err(format!("[CHECK] attach_hair_system: '{entity_id}' already has hair"));
        }
        let ent = self
            .entities
            .get(entity_id)
            .ok_or_else(|| format!("[CHECK] attach_hair_system: unknown entity '{entity_id}'"))?
            .clone();
        let poly = self.session.get_poly_part(&ent.forma_part)?;
        let to_yup = |v: geometry::core::math::Vec3| -> Vec3 {
            let a = z_up_to_y_up(v);
            Vec3::new(a[0], a[1], a[2])
        };
        let mut tris = Vec::new();
        for fi in 0..poly.faces.len() {
            for tri in poly.triangulate_face(fi) {
                tris.push((
                    to_yup(poly.verts[tri[0] as usize]),
                    to_yup(poly.verts[tri[1] as usize]),
                    to_yup(poly.verts[tri[2] as usize]),
                ));
            }
        }
        let system = motion::generate_hair_system(&tris, &spec)?;
        let count = system.strands.len();
        self.hair_systems.insert(entity_id.to_string(), system);
        self.hair_params.insert(entity_id.to_string(), params);
        self.datablocks.invalidate_frames();
        Ok(count)
    }

    /// Steps an entity's hair with XPBD strand dynamics (+ force fields,
    /// body capsule/sphere colliders, and host entity BVH mesh collision).
    pub fn step_hair_entity(
        &mut self,
        entity_id: &str,
        dt: f32,
        time_s: f32,
        fields: &[motion::ForceFieldSpec],
        colliders: &[motion::SpringBoneCollider],
    ) -> Result<(), String> {
        let params = self
            .hair_params
            .get(entity_id)
            .cloned()
            .ok_or_else(|| format!("[CHECK] step_hair_entity: '{entity_id}' has no hair params"))?;
        if !self.hair_systems.contains_key(entity_id) {
            return Err(format!("[CHECK] step_hair_entity: '{entity_id}' has no hair system"));
        }
        let host_bvh = self.effective_poly_part(entity_id).ok().and_then(|poly| {
            let verts_yup: Vec<[f32; 3]> = poly.verts.iter().map(|&v| z_up_to_y_up(v)).collect();
            let mut faces = Vec::with_capacity(poly.faces.len() * 2);
            for fi in 0..poly.faces.len() {
                for [a, b, c] in poly.triangulate_face(fi) {
                    faces.push([a as u32, b as u32, c as u32]);
                }
            }
            motion::MeshBvhCollider::from_vertices_and_indices(&verts_yup, &faces)
        });
        let system = self
            .hair_systems
            .get_mut(entity_id)
            .ok_or_else(|| format!("[CHECK] step_hair_entity: '{entity_id}' has no hair system"))?;
        if let Some(ref bvh) = host_bvh {
            motion::step_hair_system_xpbd_with_mesh_colliders(
                system,
                &params,
                fields,
                colliders,
                &[bvh],
                dt,
                time_s,
                3,
            );
        } else {
            motion::step_hair_system_xpbd(system, &params, fields, colliders, dt, time_s, 3);
        }
        self.datablocks.invalidate_frames();
        Ok(())
    }

    /// Current strand points (Y-up) for rendering/inspection.
    pub fn hair_strand_points(&self, entity_id: &str) -> Result<Vec<Vec<[f32; 3]>>, String> {
        let system = self
            .hair_systems
            .get(entity_id)
            .ok_or_else(|| format!("[CHECK] hair_strand_points: '{entity_id}' has no hair"))?;
        Ok(system
            .strands
            .iter()
            .map(|s| s.points.iter().map(|p| p.to_array()).collect())
            .collect())
    }

    /// Replaces an entity's hair dynamics params.
    pub fn set_hair_params(&mut self, entity_id: &str, params: motion::HairSimParams) -> Result<(), String> {
        if !self.hair_systems.contains_key(entity_id) {
            return Err(format!("[CHECK] set_hair_params: '{entity_id}' has no hair"));
        }
        self.hair_params.insert(entity_id.to_string(), params);
        Ok(())
    }

    // --- K-SIM7 gas volume (Mantaflow) wiring ---

    /// Attaches a gas volume grid under `name` (duplicate is a [CHECK] error).
    pub fn attach_volume_sim(&mut self, name: &str, config: motion::VolumeSimConfig) -> Result<(), String> {
        if self.volume_sims.contains_key(name) {
            return Err(format!("[CHECK] attach_volume_sim: '{name}' already exists"));
        }
        self.volume_sims.insert(name.to_string(), motion::VolumeGrid3D::new(config));
        Ok(())
    }

    /// Steps a volume grid with CFL adaptive substeps (inside the grid).
    pub fn step_volume_sim(
        &mut self,
        name: &str,
        dt: f32,
        emitters: &[motion::VolumeEmitter],
    ) -> Result<(), String> {
        let grid = self
            .volume_sims
            .get_mut(name)
            .ok_or_else(|| format!("[CHECK] step_volume_sim: unknown volume '{name}'"))?;
        grid.step(dt, emitters);
        self.datablocks.invalidate_frames();
        Ok(())
    }

    /// Adaptive-domain crop of a volume grid to its active density AABB.
    pub fn adapt_volume_domain(
        &mut self,
        name: &str,
        orig_min: [f32; 3],
        orig_max: [f32; 3],
        margin_cells: f32,
        threshold: f32,
    ) -> Result<bool, String> {
        let grid = self
            .volume_sims
            .get_mut(name)
            .ok_or_else(|| format!("[CHECK] adapt_volume_domain: unknown volume '{name}'"))?;
        Ok(grid.adapt_bounds(orig_min, orig_max, margin_cells, threshold))
    }

    /// Samples `(density_upres, temperature, rgb_color)` at a Y-up world pos.
    pub fn sample_volume_sim(
        &self,
        name: &str,
        world_pos: [f32; 3],
    ) -> Result<(f32, f32, [f32; 3]), String> {
        let grid = self
            .volume_sims
            .get(name)
            .ok_or_else(|| format!("[CHECK] sample_volume_sim: unknown volume '{name}'"))?;
        let density = grid.sample_density_upres(world_pos);
        let (_, temp) = grid.sample_trilinear(world_pos);
        let color = grid.sample_color_trilinear(world_pos);
        Ok((density, temp, color))
    }

    pub fn volume_sim_names(&self) -> Vec<&str> {
        self.volume_sims.keys().map(|s| s.as_str()).collect()
    }

    /// K-SIM21: converts one gas grid to a render-cpu `VolumeGridBox`.
    pub(crate) fn volume_grid_to_box(
        grid: &motion::VolumeGrid3D,
    ) -> render_cpu::cpu::volume::VolumeGridBox {
        let (dims, bmin, bmax, density, temperature) = grid.export_voxel_data();
        let n = dims[0] * dims[1] * dims[2];
        let color: Vec<render_cpu::ir::Vec3> =
            if grid.color_r.len() == n && grid.color_g.len() == n && grid.color_b.len() == n {
                (0..n)
                    .map(|i| {
                        render_cpu::ir::Vec3::new(grid.color_r[i], grid.color_g[i], grid.color_b[i])
                    })
                    .collect()
            } else {
                Vec::new()
            };
        render_cpu::cpu::volume::VolumeGridBox {
            dims,
            bounds_min: render_cpu::ir::Vec3::from_array(bmin),
            bounds_max: render_cpu::ir::Vec3::from_array(bmax),
            density,
            temperature,
            color,
            albedo: render_cpu::ir::Vec3::splat(0.85),
            sigma_scale: 1.5,
            emission_scale: 1.5,
            anisotropy: 0.35,
            step_rate: 1.0,
            max_steps: 0,
        }
    }

    /// K-SIM21: converts attached gas grids to render-cpu
    /// `VolumeGridBox`es for offline/CPU volumetric rendering
    /// (density/temperature + K-SIM7 RGB smoke color preserved).
    pub fn volume_grid_boxes(&self) -> Vec<render_cpu::cpu::volume::VolumeGridBox> {
        self.volume_sims
            .values()
            .map(Self::volume_grid_to_box)
            .collect()
    }

    // --- K-SIM2 soft bodies ---

    /// Attaches a goal-spring soft-body solver to an entity mesh.
    /// `goal_weights` empty = all zero (free body).
    pub fn attach_softbody_entity(
        &mut self,
        entity_id: &str,
        config: motion::SoftBodyConfig,
        goal_weights: Vec<f32>,
    ) -> Result<(), String> {
        let forma_part = self
            .entities
            .get(entity_id)
            .ok_or_else(|| format!("[CHECK] attach_softbody_entity: unknown entity '{entity_id}'"))?
            .forma_part
            .clone();
        let poly = self.session.get_poly_part(&forma_part)?;
        let sb = motion::SoftBody::from_mesh(&poly, config, goal_weights, Vec::new(), Vec::new());
        self.soft_bodies.insert(entity_id.to_string(), sb);
        self.datablocks.invalidate_frames();
        Ok(())
    }

    /// Steps an attached soft body. `goal_positions` (optional, Y-up glam
    /// converted from Forma Z-up space by the caller via evaluated verts)
    /// drive goal springs; colliders are spheres in sim space.
    pub fn step_softbody_entity(
        &mut self,
        entity_id: &str,
        dt: f32,
        goal_positions: Option<&[Vec3]>,
        fields: &[motion::ForceFieldSpec],
        colliders: &[(Vec3, f32)],
        ground_y: Option<f32>,
    ) -> Result<usize, String> {
        let sb = self
            .soft_bodies
            .get_mut(entity_id)
            .ok_or_else(|| format!("[CHECK] step_softbody_entity: no soft body for '{entity_id}'"))?;
        sb.step(dt, goal_positions, fields, colliders, ground_y);
        let alive = sb.positions.len();
        self.datablocks.invalidate_frames();
        Ok(alive)
    }

    // --- K-SIM10 particle systems ---

    /// Attaches a stepped Newtonian particle system to an entity (spawned
    /// from `spec` at `origin`, Y-up metres).
    pub fn attach_particle_system(
        &mut self,
        entity_id: &str,
        spec: &motion::EmitterSpecV1,
        origin: Vec3,
        count: usize,
        config: motion::ParticleSimConfig,
    ) -> Result<(), String> {
        if !self.entities.contains_key(entity_id) {
            return Err(format!("[CHECK] attach_particle_system: unknown entity '{entity_id}'"));
        }
        motion::validate_emitter_spec(spec)?;
        let sim = motion::ParticleSim::spawn(spec, origin, count, config);
        self.particle_sims.insert(entity_id.to_string(), sim);
        self.datablocks.invalidate_frames();
        Ok(())
    }

    /// Steps one attached particle system with force fields + sphere/ground
    /// collision and optional sub-emitters; returns alive count.
    pub fn step_particle_system(
        &mut self,
        entity_id: &str,
        dt: f32,
        fields: &[motion::ForceFieldSpec],
        colliders: &[(glam::Vec3, f32)],
        ground_y: Option<f32>,
        sub_emitters: &[motion::EmitterSpecV1],
    ) -> Result<usize, String> {
        let sim = self
            .particle_sims
            .get_mut(entity_id)
            .ok_or_else(|| format!("[CHECK] step_particle_system: no system for '{entity_id}'"))?;
        sim.step(dt, fields, colliders, ground_y, sub_emitters);
        let alive = sim.alive_count();
        self.datablocks.invalidate_frames();
        Ok(alive)
    }

    /// Current render samples of an attached particle system.
    pub fn sample_particle_system(&self, entity_id: &str) -> Vec<motion::Particle3dSample> {
        self.particle_sims
            .get(entity_id)
            .map(|s| s.samples())
            .unwrap_or_default()
    }

    /// Samples cached cloth positions for an entity at `time_s` (interpolated
    /// between baked frames). `None` when no cache covers the time.
    pub fn sample_cloth_cache(&self, entity_id: &str, time_s: f32) -> Option<Vec<[f32; 3]>> {
        let cache = self.point_caches.get(entity_id)?;
        let fps = cache
            .frame(cache.start_frame)
            .and_then(|f| f.series.get("meta.fps"))
            .and_then(|v| v.first().copied())
            .filter(|v| *v > 0.0)
            .unwrap_or(30.0);
        let flat = cache.sample_series("cloth.positions", time_s * fps)?;
        if flat.len() % 3 != 0 {
            return None;
        }
        Some(flat.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect())
    }
}
