//! Authoritative `rapier3d` rigid-body, contact, and constraint solver backend for `JoltPhysicsSystem`.
use super::body::JoltBody;
use super::contact::JoltContactManifold;
use super::joint::{constraint_bodies, constraint_meta, JoltConstraint};
use super::shape::JoltShape;
use super::system::{BrokenConstraintEvent, JoltPhysicsSystem};
use super::types::{JoltBodyId, MotionType};
use glam::{Mat3, Quat, Vec3};
use rapier3d::dynamics::{
    CCDSolver, CoefficientCombineRule, FixedJointBuilder, GenericJoint, GenericJointBuilder,
    ImpulseJointHandle, ImpulseJointSet, IntegrationParameters, IslandManager, JointAxesMask,
    JointAxis, MassProperties, MotorModel, MultibodyJointSet, RigidBodyActivation, RigidBodyBuilder, RigidBodyHandle, RigidBodySet, RigidBodyType,
    SoftBodySet, SphericalJointBuilder, SpringJointBuilder,
};
use rapier3d::geometry::{
    BroadPhaseBvh, ColliderBuilder, ColliderHandle, ColliderSet, Group, InteractionGroups,
    InteractionTestMode, NarrowPhase,
};
use rapier3d::math::{Pose, Rotation, Vector};
use rapier3d::pipeline::PhysicsPipeline;
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[inline]
fn to_rv(v: Vec3) -> Vector {
    Vector::new(v.x, v.y, v.z)
}

#[inline]
fn from_rv(v: Vector) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

#[inline]
fn to_rq(q: Quat) -> Rotation {
    let n = q.normalize();
    Rotation::from_xyzw(n.x, n.y, n.z, n.w)
}

#[inline]
fn from_rq(r: Rotation) -> Quat {
    Quat::from_xyzw(r.x, r.y, r.z, r.w).normalize()
}

#[inline]
fn to_pose(pos: Vec3, rot: Quat) -> Pose {
    Pose::from_parts(to_rv(pos), to_rq(rot))
}

#[inline]
fn interaction_groups_for(collections: u32) -> InteractionGroups {
    if collections == 0 {
        InteractionGroups::all()
    } else {
        let g = Group::from_bits_truncate(collections);
        InteractionGroups::new(g, g, InteractionTestMode::And)
    }
}

fn frame_from_two_axes(axis1: Vec3, axis2: Vec3) -> Quat {
    let x = axis1.normalize_or_zero();
    let x = if x.length_squared() > 0.5 { x } else { Vec3::X };
    let y_raw = axis2 - x * axis2.dot(x);
    let y = if y_raw.length_squared() > 1e-4 {
        y_raw.normalize()
    } else {
        let fallback = if x.y.abs() < 0.9 { Vec3::Y } else { Vec3::Z };
        (fallback - x * fallback.dot(x)).normalize()
    };
    let z = x.cross(y).normalize();
    Quat::from_mat3(&Mat3::from_cols(x, y, z)).normalize()
}

#[derive(Debug, Clone, PartialEq)]
struct SyncedBodyState {
    shape: JoltShape,
    position: Vec3,
    rotation: Quat,
    linear_velocity: Vec3,
    angular_velocity: Vec3,
    motion_type: MotionType,
    inv_mass: f32,
    local_inv_inertia: Vec3,
    friction: f32,
    restitution: f32,
    linear_damping: f32,
    angular_damping: f32,
    gravity_factor: f32,
    sleeping: bool,
    collision_collections: u32,
    sleep_linear_threshold: f32,
    sleep_angular_threshold: f32,
}

impl SyncedBodyState {
    fn from_body(b: &JoltBody) -> Self {
        Self {
            shape: b.shape.clone(),
            position: b.position,
            rotation: b.rotation,
            linear_velocity: b.linear_velocity,
            angular_velocity: b.angular_velocity,
            motion_type: b.motion_type,
            inv_mass: b.inv_mass,
            local_inv_inertia: b.local_inv_inertia,
            friction: b.friction,
            restitution: b.restitution,
            linear_damping: b.linear_damping,
            angular_damping: b.angular_damping,
            gravity_factor: b.gravity_factor,
            sleeping: b.sleeping,
            collision_collections: b.collision_collections,
            sleep_linear_threshold: b.sleep_linear_threshold,
            sleep_angular_threshold: b.sleep_angular_threshold,
        }
    }
}

pub(crate) struct RapierBackend {
    physics_pipeline: PhysicsPipeline,
    island_manager: IslandManager,
    broad_phase: BroadPhaseBvh,
    narrow_phase: NarrowPhase,
    bodies: RigidBodySet,
    colliders: ColliderSet,
    impulse_joints: ImpulseJointSet,
    multibody_joints: MultibodyJointSet,
    soft_bodies: SoftBodySet,
    ccd_solver: CCDSolver,
    body_handles: BTreeMap<JoltBodyId, (RigidBodyHandle, ColliderHandle)>,
    collider_to_body: HashMap<ColliderHandle, JoltBodyId>,
    synced_bodies: BTreeMap<JoltBodyId, SyncedBodyState>,
    joint_handles: Vec<(usize, Option<ImpulseJointHandle>)>,
    synced_constraints: Vec<JoltConstraint>,
    synced_allow_sleeping: bool,
    synced_sub_dt: f32,
}

impl Default for RapierBackend {
    fn default() -> Self {
        Self {
            physics_pipeline: PhysicsPipeline::new(),
            island_manager: IslandManager::new(),
            broad_phase: BroadPhaseBvh::new(),
            narrow_phase: NarrowPhase::new(),
            bodies: RigidBodySet::new(),
            colliders: ColliderSet::new(),
            impulse_joints: ImpulseJointSet::new(),
            multibody_joints: MultibodyJointSet::new(),
            soft_bodies: SoftBodySet::new(),
            ccd_solver: CCDSolver::new(),
            body_handles: BTreeMap::new(),
            collider_to_body: HashMap::new(),
            synced_bodies: BTreeMap::new(),
            joint_handles: Vec::new(),
            synced_constraints: Vec::new(),
            synced_allow_sleeping: true,
            synced_sub_dt: 1.0 / 600.0,
        }
    }
}

impl std::fmt::Debug for RapierBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RapierBackend")
            .field("bodies", &self.body_handles.len())
            .field("joints", &self.joint_handles.len())
            .finish()
    }
}

impl Clone for RapierBackend {
    fn clone(&self) -> Self {
        // Fresh backend cleanly rebuilds from `JoltPhysicsSystem`'s serialized state on next `update`.
        Self::default()
    }
}

fn build_rapier_body_activation(b: &JoltBody, allow_sleeping: bool) -> RigidBodyActivation {
    if !allow_sleeping || b.motion_type != MotionType::Dynamic {
        return RigidBodyActivation::cannot_sleep();
    }
    let mut act = if b.sleeping {
        RigidBodyActivation::inactive()
    } else {
        RigidBodyActivation::active()
    };
    act.normalized_linear_threshold = b.sleep_linear_threshold.max(1e-4);
    act.angular_threshold = b.sleep_angular_threshold.max(1e-4);
    act
}

fn build_rapier_joint(jc: &JoltConstraint, sub_dt: f32) -> GenericJoint {
    let dt = sub_dt.max(1e-5);
    match jc {
        JoltConstraint::Fixed {
            anchor_a,
            anchor_b,
            rel_rot,
            disable_linked_collisions,
            ..
        } => {
            let mut j = FixedJointBuilder::new()
                .local_frame1(to_pose(*anchor_a, *rel_rot))
                .local_frame2(to_pose(*anchor_b, Quat::IDENTITY))
                .build();
            j.set_contacts_enabled(!*disable_linked_collisions);
            j.into()
        }
        JoltConstraint::Point {
            anchor_a,
            anchor_b,
            disable_linked_collisions,
            ..
        } => {
            let mut j = SphericalJointBuilder::new()
                .local_anchor1(to_rv(*anchor_a))
                .local_anchor2(to_rv(*anchor_b))
                .build();
            j.set_contacts_enabled(!*disable_linked_collisions);
            j.into()
        }
        JoltConstraint::Distance {
            anchor_a,
            anchor_b,
            min_dist,
            max_dist,
            disable_linked_collisions,
            ..
        } => {
            let lo = min_dist.max(0.0);
            let hi = max_dist.max(lo);
            GenericJointBuilder::new(JointAxesMask::empty())
                .coupled_axes(JointAxesMask::LIN_AXES)
                .local_anchor1(to_rv(*anchor_a))
                .local_anchor2(to_rv(*anchor_b))
                .limits(JointAxis::LinX, [lo, hi])
                .contacts_enabled(!*disable_linked_collisions)
                .build()
        }
        JoltConstraint::Hinge {
            anchor_a,
            anchor_b,
            axis_a,
            axis_b,
            min_angle_rad,
            max_angle_rad,
            disable_linked_collisions,
            ..
        } => {
            let mut b = GenericJointBuilder::new(JointAxesMask::LOCKED_REVOLUTE_AXES)
                .local_anchor1(to_rv(*anchor_a))
                .local_anchor2(to_rv(*anchor_b))
                .local_axis1(to_rv(axis_a.normalize_or_zero()))
                .local_axis2(to_rv(axis_b.normalize_or_zero()))
                .contacts_enabled(!*disable_linked_collisions);
            if min_angle_rad < max_angle_rad
                && (*max_angle_rad - *min_angle_rad) < std::f32::consts::TAU - 1e-4
            {
                b = b.limits(JointAxis::AngX, [*min_angle_rad, *max_angle_rad]);
            }
            b.build()
        }
        JoltConstraint::SwingTwist {
            anchor_a,
            anchor_b,
            max_swing_rad,
            max_twist_rad,
            disable_linked_collisions,
            ..
        } => {
            let swing = max_swing_rad.abs();
            let twist = max_twist_rad.abs();
            let mut b = GenericJointBuilder::new(JointAxesMask::LOCKED_SPHERICAL_AXES)
                .local_anchor1(to_rv(*anchor_a))
                .local_anchor2(to_rv(*anchor_b))
                .contacts_enabled(!*disable_linked_collisions);
            if twist > 0.0 && twist < std::f32::consts::PI {
                b = b.limits(JointAxis::AngX, [-twist, twist]);
            }
            if swing > 0.0 && swing < std::f32::consts::PI {
                b = b
                    .limits(JointAxis::AngY, [-swing, swing])
                    .limits(JointAxis::AngZ, [-swing, swing]);
            }
            b.build()
        }
        JoltConstraint::Spring {
            rest_length,
            stiffness,
            damping,
            disable_linked_collisions,
            ..
        } => {
            let mut j = SpringJointBuilder::new(*rest_length, *stiffness, *damping)
                .spring_model(MotorModel::ForceBased)
                .contacts_enabled(!*disable_linked_collisions)
                .build();
            j.set_contacts_enabled(!*disable_linked_collisions);
            j.into()
        }
        JoltConstraint::Universal {
            anchor_a,
            anchor_b,
            axis_a,
            axis_b,
            axis2_a,
            axis2_b,
            disable_linked_collisions,
            ..
        } => {
            let rot_a = frame_from_two_axes(*axis_a, *axis2_a);
            let rot_b = frame_from_two_axes(*axis_b, *axis2_b);
            GenericJointBuilder::new(
                JointAxesMask::LIN_X
                    | JointAxesMask::LIN_Y
                    | JointAxesMask::LIN_Z
                    | JointAxesMask::ANG_Z,
            )
            .local_frame1(to_pose(*anchor_a, rot_a))
            .local_frame2(to_pose(*anchor_b, rot_b))
            .contacts_enabled(!*disable_linked_collisions)
            .build()
        }
        JoltConstraint::Slider {
            anchor_a,
            anchor_b,
            axis_a,
            axis_b,
            limit_min,
            limit_max,
            disable_linked_collisions,
            ..
        } => {
            let mut b = GenericJointBuilder::new(JointAxesMask::LOCKED_PRISMATIC_AXES)
                .local_anchor1(to_rv(*anchor_a))
                .local_anchor2(to_rv(*anchor_b))
                .local_axis1(to_rv(axis_a.normalize_or_zero()))
                .local_axis2(to_rv(axis_b.normalize_or_zero()))
                .contacts_enabled(!*disable_linked_collisions);
            if limit_min <= limit_max {
                b = b.limits(JointAxis::LinX, [*limit_min, *limit_max]);
            }
            b.build()
        }
        JoltConstraint::Piston {
            anchor_a,
            anchor_b,
            axis_a,
            axis_b,
            limit_min,
            limit_max,
            motor_speed,
            motor_max_force,
            disable_linked_collisions,
            ..
        } => {
            let max_f = if *motor_max_force > 0.0 {
                *motor_max_force
            } else {
                f32::MAX
            };
            let mut b = GenericJointBuilder::new(JointAxesMask::LOCKED_PRISMATIC_AXES)
                .local_anchor1(to_rv(*anchor_a))
                .local_anchor2(to_rv(*anchor_b))
                .local_axis1(to_rv(axis_a.normalize_or_zero()))
                .local_axis2(to_rv(axis_b.normalize_or_zero()))
                .motor_velocity(JointAxis::LinX, *motor_speed, 10.0)
                .motor_max_force(JointAxis::LinX, max_f)
                .contacts_enabled(!*disable_linked_collisions);
            if limit_min <= limit_max {
                b = b.limits(JointAxis::LinX, [*limit_min, *limit_max]);
            }
            b.build()
        }
        JoltConstraint::Motor {
            anchor_a,
            anchor_b,
            axis_a,
            axis_b,
            target_speed,
            max_impulse,
            disable_linked_collisions,
            ..
        } => {
            let max_f = if *max_impulse > 0.0 {
                *max_impulse / dt
            } else {
                1.0e6
            };
            let locked = if *anchor_a != Vec3::ZERO || *anchor_b != Vec3::ZERO {
                JointAxesMask::LOCKED_REVOLUTE_AXES
            } else {
                // Pure angular motor drive (Blender MOTOR semantics): keep translation free
                // so separate bodies do not snap inside each other at the origin.
                JointAxesMask::ANG_Y | JointAxesMask::ANG_Z
            };
            GenericJointBuilder::new(locked)
                .local_anchor1(to_rv(*anchor_a))
                .local_anchor2(to_rv(*anchor_b))
                .local_axis1(to_rv(axis_a.normalize_or_zero()))
                .local_axis2(to_rv(axis_b.normalize_or_zero()))
                .motor_velocity(JointAxis::AngX, *target_speed, 12.0)
                .motor_max_force(JointAxis::AngX, max_f)
                .contacts_enabled(!*disable_linked_collisions)
                .build()
        }
        JoltConstraint::Generic6Dof {
            anchor_a,
            anchor_b,
            linear_min,
            linear_max,
            angular_min,
            angular_max,
            linear_drive_velocity,
            angular_drive_velocity,
            drive_max_force,
            disable_linked_collisions,
            ..
        } => {
            let max_f = if *drive_max_force > 0.0 {
                *drive_max_force
            } else {
                f32::MAX
            };
            let mut b = GenericJointBuilder::new(JointAxesMask::empty())
                .local_anchor1(to_rv(*anchor_a))
                .local_anchor2(to_rv(*anchor_b))
                .contacts_enabled(!*disable_linked_collisions);
            let lin_axes = [
                (JointAxis::LinX, linear_min.x, linear_max.x, linear_drive_velocity.x),
                (JointAxis::LinY, linear_min.y, linear_max.y, linear_drive_velocity.y),
                (JointAxis::LinZ, linear_min.z, linear_max.z, linear_drive_velocity.z),
            ];
            for (ax, lo, hi, v) in lin_axes {
                if lo <= hi {
                    b = b.limits(ax, [lo, hi]);
                }
                if v.abs() > 1e-6 {
                    b = b.motor_velocity(ax, v, 10.0).motor_max_force(ax, max_f);
                }
            }
            let ang_axes = [
                (JointAxis::AngX, angular_min.x, angular_max.x, angular_drive_velocity.x),
                (JointAxis::AngY, angular_min.y, angular_max.y, angular_drive_velocity.y),
                (JointAxis::AngZ, angular_min.z, angular_max.z, angular_drive_velocity.z),
            ];
            for (ax, lo, hi, v) in ang_axes {
                if lo <= hi && (hi - lo) < std::f32::consts::TAU - 1e-4 {
                    b = b.limits(ax, [lo, hi]);
                }
                if v.abs() > 1e-6 {
                    b = b.motor_velocity(ax, v, 10.0).motor_max_force(ax, max_f);
                }
            }
            b.build()
        }
        JoltConstraint::Generic6DofSpring {
            anchor_a,
            anchor_b,
            linear_stiffness,
            linear_damping,
            angular_stiffness,
            angular_damping,
            disable_linked_collisions,
            ..
        } => {
            let mut b = GenericJointBuilder::new(JointAxesMask::empty())
                .local_anchor1(to_rv(*anchor_a))
                .local_anchor2(to_rv(*anchor_b))
                .contacts_enabled(!*disable_linked_collisions);
            let axes = [
                (JointAxis::LinX, linear_stiffness.x, linear_damping.x),
                (JointAxis::LinY, linear_stiffness.y, linear_damping.y),
                (JointAxis::LinZ, linear_stiffness.z, linear_damping.z),
                (JointAxis::AngX, angular_stiffness.x, angular_damping.x),
                (JointAxis::AngY, angular_stiffness.y, angular_damping.y),
                (JointAxis::AngZ, angular_stiffness.z, angular_damping.z),
            ];
            for (ax, k, c) in axes {
                if k > 0.0 || c > 0.0 {
                    b = b
                        .motor_model(ax, MotorModel::ForceBased)
                        .motor_position(ax, 0.0, k, c);
                }
            }
            b.build()
        }
    }
}

impl RapierBackend {
    fn insert_body(&mut self, b: &JoltBody, allow_sleeping: bool) {
        let rb_type = match b.motion_type {
            MotionType::Static => RigidBodyType::Fixed,
            MotionType::Kinematic => RigidBodyType::KinematicPositionBased,
            MotionType::Dynamic => RigidBodyType::Dynamic,
        };
        let mut rb_builder = RigidBodyBuilder::new(rb_type)
            .pose(to_pose(b.position, b.rotation))
            .linvel(to_rv(b.linear_velocity))
            .angvel(to_rv(b.angular_velocity))
            .linear_damping(b.linear_damping)
            .angular_damping(b.angular_damping)
            .gravity_scale(b.gravity_factor)
            .ccd_enabled(b.motion_type == MotionType::Dynamic && b.ccd_enabled)
            .sleeping(b.sleeping);
        if b.motion_type == MotionType::Dynamic && b.inv_mass > 0.0 {
            let mass = 1.0 / b.inv_mass;
            let ii = b.local_inv_inertia;
            let ip = Vec3::new(
                if ii.x > 1e-9 { 1.0 / ii.x } else { mass * 0.05 },
                if ii.y > 1e-9 { 1.0 / ii.y } else { mass * 0.05 },
                if ii.z > 1e-9 { 1.0 / ii.z } else { mass * 0.05 },
            );
            rb_builder = rb_builder
                .additional_mass_properties(MassProperties::new(Vector::ZERO, mass, to_rv(ip)));
        }
        let mut rb = rb_builder.build();
        *rb.activation_mut() = build_rapier_body_activation(b, allow_sleeping);
        let rb_handle = self.bodies.insert(rb);

        let (shared_shape, local_off) = b.shape.to_shared_shape();
        let groups = interaction_groups_for(b.collision_collections);
        let collider = ColliderBuilder::new(shared_shape)
            .position(Pose::from_parts(to_rv(local_off), Rotation::IDENTITY))
            .density(0.0)
            .mass(0.0)
            .friction(b.friction)
            .friction_combine_rule(CoefficientCombineRule::Average)
            .restitution(b.restitution)
            .restitution_combine_rule(CoefficientCombineRule::Max)
            .collision_groups(groups)
            .solver_groups(groups)
            .build();
        let col_handle =
            self.colliders
                .insert_with_parent(collider, rb_handle, &mut self.bodies);
        self.body_handles.insert(b.id, (rb_handle, col_handle));
        self.collider_to_body.insert(col_handle, b.id);
        self.synced_bodies
            .insert(b.id, SyncedBodyState::from_body(b));
    }

    fn remove_body(&mut self, id: JoltBodyId) {
        if let Some((rb_handle, col_handle)) = self.body_handles.remove(&id) {
            self.collider_to_body.remove(&col_handle);
            self.bodies.remove(
                rb_handle,
                &mut self.island_manager,
                &mut self.colliders,
                &mut self.impulse_joints,
                &mut self.multibody_joints,
                &mut self.soft_bodies,
                true,
            );
        }
        self.synced_bodies.remove(&id);
    }

    fn rebuild_joints(&mut self, constraints: &[JoltConstraint], sub_dt: f32) {
        let old: Vec<ImpulseJointHandle> = self
            .joint_handles
            .drain(..)
            .filter_map(|(_, h)| h)
            .collect();
        for h in old {
            self.impulse_joints.remove(h, true);
        }
        for (idx, jc) in constraints.iter().enumerate() {
            let (id_a, id_b) = constraint_bodies(jc);
            let handle = if let (Some(&(ha, _)), Some(&(hb, _))) =
                (self.body_handles.get(&id_a), self.body_handles.get(&id_b))
            {
                let joint = build_rapier_joint(jc, sub_dt);
                Some(self.impulse_joints.insert(ha, hb, joint, true))
            } else {
                None
            };
            self.joint_handles.push((idx, handle));
        }
        self.synced_constraints = constraints.to_vec();
        self.synced_sub_dt = sub_dt;
    }

    fn sync_from_system(&mut self, sys: &mut JoltPhysicsSystem, sub_dt: f32) {
        let removed: Vec<JoltBodyId> = self
            .body_handles
            .keys()
            .copied()
            .filter(|id| !sys.bodies.contains_key(id))
            .collect();
        let mut structural_change = !removed.is_empty();
        for id in removed {
            self.remove_body(id);
        }

        let sleep_policy_changed = self.synced_allow_sleeping != sys.allow_sleeping;
        self.synced_allow_sleeping = sys.allow_sleeping;

        let ids: Vec<JoltBodyId> = sys.bodies.keys().copied().collect();
        for id in ids {
            let b = sys.bodies.get_mut(&id).expect("body present");
            if !self.body_handles.contains_key(&id) {
                self.insert_body(b, sys.allow_sleeping);
                structural_change = true;
            } else {
                let Some(prev) = self.synced_bodies.get(&id) else {
                    self.remove_body(id);
                    self.insert_body(b, sys.allow_sleeping);
                    structural_change = true;
                    continue;
                };
                let cur = SyncedBodyState::from_body(b);
                if cur != *prev || sleep_policy_changed {
                    let needs_recreate = cur.motion_type != prev.motion_type
                        || cur.inv_mass != prev.inv_mass
                        || cur.local_inv_inertia != prev.local_inv_inertia;
                    if needs_recreate {
                        self.remove_body(id);
                        self.insert_body(b, sys.allow_sleeping);
                        structural_change = true;
                    } else {
                        let (rb_h, col_h) = self.body_handles[&id];
                        if let Some(rb) = self.bodies.get_mut(rb_h) {
                            let wake = !cur.sleeping;
                            if cur.position != prev.position || cur.rotation != prev.rotation {
                                rb.set_position(to_pose(cur.position, cur.rotation), wake);
                            }
                            if cur.linear_velocity != prev.linear_velocity {
                                rb.set_linvel(to_rv(cur.linear_velocity), wake);
                            }
                            if cur.angular_velocity != prev.angular_velocity {
                                rb.set_angvel(to_rv(cur.angular_velocity), wake);
                            }
                            rb.set_linear_damping(cur.linear_damping);
                            rb.set_angular_damping(cur.angular_damping);
                            rb.set_gravity_scale(cur.gravity_factor, false);
                            *rb.activation_mut() =
                                build_rapier_body_activation(b, sys.allow_sleeping);
                        }
                        if let Some(col) = self.colliders.get_mut(col_h) {
                            if cur.shape != prev.shape {
                                let (shared_shape, local_off) = cur.shape.to_shared_shape();
                                col.set_shape(shared_shape);
                                col.set_position_wrt_parent(Pose::from_parts(
                                    to_rv(local_off),
                                    Rotation::IDENTITY,
                                ));
                            }
                            col.set_friction(cur.friction);
                            col.set_restitution(cur.restitution);
                            if cur.collision_collections != prev.collision_collections {
                                let groups = interaction_groups_for(cur.collision_collections);
                                col.set_collision_groups(groups);
                                col.set_solver_groups(groups);
                            }
                        }
                        self.synced_bodies.insert(id, cur);
                    }
                }
            }
            if let Some(&(rb_h, _)) = self.body_handles.get(&id) {
                if let Some(rb) = self.bodies.get_mut(rb_h) {
                    rb.reset_forces(false);
                    rb.reset_torques(false);
                    if b.force.length_squared() > 0.0 {
                        rb.add_force(to_rv(b.force), true);
                    }
                    if b.torque.length_squared() > 0.0 {
                        rb.add_torque(to_rv(b.torque), true);
                    }
                    b.force = Vec3::ZERO;
                    b.torque = Vec3::ZERO;
                }
            }
        }

        if structural_change
            || self.synced_constraints != sys.constraints
            || (self.synced_sub_dt - sub_dt).abs() > 1e-6
        {
            self.rebuild_joints(&sys.constraints, sub_dt);
        }
    }

    fn write_back_to_system(
        &mut self,
        sys: &mut JoltPhysicsSystem,
    ) -> Vec<JoltContactManifold> {
        for (&id, &(rb_h, _)) in &self.body_handles {
            if let (Some(rb), Some(b)) = (self.bodies.get(rb_h), sys.bodies.get_mut(&id)) {
                let pose = rb.position();
                b.position = from_rv(pose.translation);
                b.rotation = from_rq(pose.rotation);
                b.linear_velocity = from_rv(rb.linvel());
                b.angular_velocity = from_rv(rb.angvel());
                b.sleeping = rb.is_sleeping();
                self.synced_bodies
                    .insert(id, SyncedBodyState::from_body(b));
            }
        }

        let mut contacts = Vec::new();
        for pair in self.narrow_phase.contact_pairs() {
            if !pair.has_any_active_contact() {
                continue;
            }
            let Some(&id_a) = self.collider_to_body.get(&pair.collider1) else {
                continue;
            };
            let Some(&id_b) = self.collider_to_body.get(&pair.collider2) else {
                continue;
            };
            let (Some(ba), Some(bb)) = (sys.bodies.get(&id_a), sys.bodies.get(&id_b)) else {
                continue;
            };
            let Some((manifold, contact)) = pair.find_deepest_contact() else {
                continue;
            };
            let col1_pos = self.colliders[pair.collider1].position();
            let world_p1 = *col1_pos * contact.local_p1;
            let n = manifold.data.normal;
            let mut normal = from_rv(n).normalize_or_zero();
            if normal.length_squared() < 0.5 {
                normal = Vec3::Y;
            }
            let imp = pair.total_impulse_magnitude().max(contact.data.impulse.abs());
            contacts.push(JoltContactManifold {
                body_a: id_a,
                body_b: id_b,
                label_a: ba.label.clone(),
                label_b: bb.label.clone(),
                point: from_rv(world_p1),
                normal,
                penetration: (-contact.dist).max(0.0),
                friction: 0.5 * (ba.friction + bb.friction),
                restitution: ba.restitution.max(bb.restitution),
                normal_impulse: imp,
            });
        }
        contacts
    }

    pub(crate) fn step_system(
        &mut self,
        sys: &mut JoltPhysicsSystem,
        dt: f32,
    ) -> Vec<JoltContactManifold> {
        let min_rate_steps = (dt * 60.0).ceil().max(1.0) as usize;
        let n = (sys.substeps.max(1) as usize)
            .max(min_rate_steps)
            .min(240);
        let sub_dt = (dt / (n as f32)).max(1e-5);

        self.sync_from_system(sys, sub_dt);

        let max_override = sys
            .constraints
            .iter()
            .map(|jc| constraint_meta(jc).2 as usize)
            .max()
            .unwrap_or(0);
        let solver_iters = sys.velocity_steps.max(4).max(max_override);

        let mut params = IntegrationParameters::default();
        params.dt = sub_dt;
        params.num_solver_iterations = solver_iters;
        params.num_internal_pgs_iterations = sys.position_steps.max(1);
        params.normalized_allowed_linear_error = sys.slop.max(0.001);
        params.warmstart_joints = true;

        let gravity = to_rv(sys.gravity);
        let mut broken_indices: BTreeSet<usize> = BTreeSet::new();

        for sub_idx in 0..n {
            // Check fast-separating breakable constraints before stepping and real solver impulses after stepping.
            for (ci, maybe_h) in &self.joint_handles {
                if broken_indices.contains(ci) {
                    continue;
                }
                let (threshold, _, _) = constraint_meta(&sys.constraints[*ci]);
                if threshold <= 0.0 {
                    continue;
                }
                if let Some(h) = maybe_h {
                    let (a_id, b_id) = constraint_bodies(&sys.constraints[*ci]);
                    if let (Some(&(ha, _)), Some(&(hb, _))) =
                        (self.body_handles.get(&a_id), self.body_handles.get(&b_id))
                    {
                        let va = from_rv(self.bodies[ha].linvel());
                        let vb = from_rv(self.bodies[hb].linvel());
                        let ma = sys.bodies.get(&a_id).map(|b| b.inv_mass).unwrap_or(0.0);
                        let mb = sys.bodies.get(&b_id).map(|b| b.inv_mass).unwrap_or(0.0);
                        let rel = (vb - va).length() * (ma + mb).max(0.0);
                        let solved_imp = self
                            .impulse_joints
                            .get(*h)
                            .map(|j| j.impulses.iter().map(|v| v * v).sum::<f32>().sqrt())
                            .unwrap_or(0.0);
                        let mag = solved_imp.max(rel);
                        if mag > threshold {
                            broken_indices.insert(*ci);
                            sys.broken_constraints.push(BrokenConstraintEvent {
                                body_a: a_id,
                                body_b: b_id,
                                impulse: mag,
                            });
                        }
                    }
                }
            }
            for &ci in &broken_indices {
                if let Some(Some(h)) = self.joint_handles.get_mut(ci).map(|(_, h)| h.take()) {
                    self.impulse_joints.remove(h, true);
                }
            }

            let _ = sub_idx;
            self.physics_pipeline.step(
                gravity,
                &params,
                &mut self.island_manager,
                &mut self.broad_phase,
                &mut self.narrow_phase,
                &mut self.bodies,
                &mut self.colliders,
                &mut self.impulse_joints,
                &mut self.multibody_joints,
                &mut self.soft_bodies,
                &mut self.ccd_solver,
                &(),
                &(),
            );
        }

        if !broken_indices.is_empty() {
            sys.constraints = sys
                .constraints
                .iter()
                .enumerate()
                .filter(|(i, _)| !broken_indices.contains(i))
                .map(|(_, c)| c.clone())
                .collect();
            self.rebuild_joints(&sys.constraints, sub_dt);
        }

        self.write_back_to_system(sys)
    }
}
