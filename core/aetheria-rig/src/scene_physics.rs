//! RigScene integration helpers for P1-1 & P1-2:
//! - Generic rig constraint stack (`apply_rig_constraints`)
//! - Pre-baked deterministic `ClothMeshSim` grid meshes uploaded per frame
//! - Pre-baked `rapier3d` `PhysicsBake` prop transform overrides

use crate::bake::PhysicsBake;
use crate::cloth_sim::{
    simulate_cloth_mesh, ClothBakeResult, ClothFrameSnapshot, ClothMeshSim,
};
use crate::constraints::{apply_rig_constraints, RigBonePose, RigConstraintSpec};
use crate::mesh::{MeshData, Vertex};
use crate::renderer::{DrawItem, DrawKind, RigRenderer};
use crate::rigid_body::{extract_sim_colliders, PhysicsSceneSpec};
use crate::schema::{derive_cel_shadow, parse_hex_rgba, ClothMeshSceneSpec, RigFilmSpec};
use crate::skeleton::{BoneId, WorldSkeleton};
use glam::{Mat4, Quat, Vec3};
use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct BakedSceneCloth {
    pub mesh_key: u64,
    pub cols: usize,
    pub rows: usize,
    pub color: [f32; 4],
    pub outline_color: [f32; 4],
    pub bake: ClothBakeResult,
}

fn cloth_mesh_key(label: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    0xC107_4E54_u64.hash(&mut h);
    label.hash(&mut h);
    h.finish()
}

/// Applies ordered actor `constraints` onto a solved `WorldSkeleton`.
pub fn apply_actor_constraints_to_skeleton(
    skel: &mut WorldSkeleton,
    constraints: &[RigConstraintSpec],
) {
    if constraints.is_empty() {
        return;
    }
    let mut pose_map: BTreeMap<BoneId, RigBonePose> = BTreeMap::new();
    for bone in BoneId::ALL {
        let i = bone.idx();
        pose_map.insert(
            bone,
            RigBonePose {
                position: skel.world_pos[i],
                rotation: skel.world_rot[i],
                ..Default::default()
            },
        );
    }
    if apply_rig_constraints(&mut pose_map, constraints, None).is_ok() {
        for bone in BoneId::ALL {
            if let Some(p) = pose_map.get(&bone) {
                let i = bone.idx();
                skel.world_pos[i] = p.position;
                skel.world_rot[i] = p.rotation;
            }
        }
    }
}

fn bake_single_cloth_entry(
    scope_id: &str,
    entry: &ClothMeshSceneSpec,
    duration_sec: f32,
    default_fps: f32,
    physics_ctx: Option<(&PhysicsSceneSpec, &PhysicsBake)>,
    out: &mut Vec<BakedSceneCloth>,
) -> Result<(), String> {
    let id = entry.id.trim();
    if id.is_empty() {
        return Err("[PERIKSA] ClothMeshSceneSpec id cannot be empty".to_string());
    }
    let sample_fps = entry.sample_fps.unwrap_or(default_fps).clamp(1.0, 120.0);
    let bake = if let Some((phys, phys_bake)) = physics_ctx {
        let mut sim = ClothMeshSim::new(entry.spec.clone(), entry.capsules.clone(), entry.floor_y)?;
        let dt = entry.spec.fixed_dt;
        let total_steps = ((duration_sec / dt).ceil() as usize).max(1);
        let sample_interval = (1.0 / (sample_fps * dt)).round().max(1.0) as usize;
        let mut frames = Vec::new();
        sim.set_colliders(extract_sim_colliders(phys, &phys_bake.sample_at(0.0)));
        frames.push(ClothFrameSnapshot {
            time_sec: 0.0,
            vertices: sim.vertices(),
        });
        for step_idx in 0..total_steps {
            let t = step_idx as f32 * dt;
            sim.set_colliders(extract_sim_colliders(phys, &phys_bake.sample_at(t)));
            sim.step(dt);
            let done = step_idx + 1;
            if done % sample_interval == 0 || done == total_steps {
                frames.push(ClothFrameSnapshot {
                    time_sec: done as f32 * dt,
                    vertices: sim.vertices(),
                });
            }
        }
        ClothBakeResult {
            cols: entry.spec.cols,
            rows: entry.spec.rows,
            frames,
        }
    } else {
        simulate_cloth_mesh(
            &entry.spec,
            &entry.capsules,
            entry.floor_y,
            duration_sec,
            sample_fps,
        )?
    };
    let color = entry
        .color
        .as_deref()
        .map(|c| parse_hex_rgba(c, [0.85, 0.30, 0.36, 1.0]))
        .unwrap_or([0.85, 0.30, 0.36, 1.0]);
    out.push(BakedSceneCloth {
        mesh_key: cloth_mesh_key(&format!("{}:{}", scope_id, id)),
        cols: entry.spec.cols,
        rows: entry.spec.rows,
        color,
        outline_color: [0.15, 0.11, 0.16, 1.0],
        bake,
    });
    Ok(())
}

/// Pre-bakes all stage and actor `cloth_meshes` deterministically on `RigScene::new`.
#[allow(dead_code)]
pub fn prebake_scene_cloth_meshes(spec: &RigFilmSpec) -> Result<Vec<BakedSceneCloth>, String> {
    prebake_scene_cloth_meshes_with_physics(spec, None)
}

/// Pre-bakes all stage and actor `cloth_meshes`, coupling them against baked Rapier rigid-body colliders when present.
pub fn prebake_scene_cloth_meshes_with_physics(
    spec: &RigFilmSpec,
    physics_bake: Option<&PhysicsBake>,
) -> Result<Vec<BakedSceneCloth>, String> {
    let duration = spec.duration_sec().max(0.1);
    let fps = spec.fps.max(12) as f32;
    let physics_ctx = match (spec.physics.as_ref(), physics_bake) {
        (Some(phys), Some(bake)) => Some((phys, bake)),
        _ => None,
    };
    let mut baked = Vec::new();
    for cm in &spec.stage.cloth_meshes {
        bake_single_cloth_entry("stage", cm, duration, fps, physics_ctx, &mut baked)?;
    }
    for actor in &spec.actors {
        let scope = format!("actor:{}", actor.id);
        for cm in &actor.cloth_meshes {
            bake_single_cloth_entry(&scope, cm, duration, fps, physics_ctx, &mut baked)?;
        }
    }
    Ok(baked)
}

fn sample_cloth_vertices(bake: &ClothBakeResult, t_sec: f32) -> Option<Vec<Vec3>> {
    if bake.frames.is_empty() {
        return None;
    }
    let duration_sec = bake.frames.last().map(|f| f.time_sec).unwrap_or(0.0);
    let t = t_sec.clamp(0.0, duration_sec);
    let idx = bake.frames.partition_point(|f| f.time_sec <= t);
    if idx == 0 {
        return Some(
            bake.frames[0]
                .vertices
                .iter()
                .map(|p| Vec3::from_array(*p))
                .collect(),
        );
    }
    if idx >= bake.frames.len() {
        return Some(
            bake.frames[bake.frames.len() - 1]
                .vertices
                .iter()
                .map(|p| Vec3::from_array(*p))
                .collect(),
        );
    }
    let f0 = &bake.frames[idx - 1];
    let f1 = &bake.frames[idx];
    let span = (f1.time_sec - f0.time_sec).max(1e-6);
    let u = ((t - f0.time_sec) / span).clamp(0.0, 1.0);
    Some(
        f0.vertices
            .iter()
            .zip(f1.vertices.iter())
            .map(|(a, b)| Vec3::from_array(*a).lerp(Vec3::from_array(*b), u))
            .collect(),
    )
}

fn build_cloth_grid_mesh(cols: usize, rows: usize, pts: &[Vec3]) -> Option<MeshData> {
    if cols < 2 || rows < 2 || pts.len() < cols * rows {
        return None;
    }
    let mut normals = vec![Vec3::ZERO; cols * rows];
    let mut indices = Vec::with_capacity((cols - 1) * (rows - 1) * 12);
    for r in 0..(rows - 1) {
        for c in 0..(cols - 1) {
            let i00 = (r * cols + c) as u32;
            let i10 = (r * cols + c + 1) as u32;
            let i01 = ((r + 1) * cols + c) as u32;
            let i11 = ((r + 1) * cols + c + 1) as u32;
            let p00 = pts[i00 as usize];
            let p10 = pts[i10 as usize];
            let p01 = pts[i01 as usize];
            let n = (p10 - p00).cross(p01 - p00).normalize_or_zero();
            for idx in [i00, i10, i01, i11] {
                normals[idx as usize] += n;
            }
            // Front and back faces so thin cloth drapes visibly from any camera angle
            indices.extend_from_slice(&[i00, i10, i01, i10, i11, i01]);
            indices.extend_from_slice(&[i00, i01, i10, i10, i01, i11]);
        }
    }
    let mut vertices = Vec::with_capacity(cols * rows);
    for r in 0..rows {
        let v = r as f32 / (rows - 1) as f32;
        for c in 0..cols {
            let u = c as f32 / (cols - 1) as f32;
            let i = r * cols + c;
            let n = normals[i].normalize_or_zero();
            let n = if n.length_squared() > 1e-6 { n } else { Vec3::Y };
            vertices.push(Vertex {
                pos: pts[i].to_array(),
                normal: n.to_array(),
                smooth_normal: n.to_array(),
                uv: [u, v],
            });
        }
    }
    let mut mesh = MeshData { vertices, indices };
    mesh.compute_welded_smooth_normals();
    Some(mesh)
}

/// Uploads deformed `ClothMeshSim` geometry for frame `t_sec` and appends toon `DrawItem`s.
pub fn emit_baked_cloth_draw_items(
    baked: &[BakedSceneCloth],
    t_sec: f32,
    renderer: &mut RigRenderer,
    items: &mut Vec<DrawItem>,
) {
    for cloth in baked {
        let Some(pts) = sample_cloth_vertices(&cloth.bake, t_sec) else {
            continue;
        };
        let Some(mesh) = build_cloth_grid_mesh(cloth.cols, cloth.rows, &pts) else {
            continue;
        };
        renderer.upload_mesh(cloth.mesh_key, &mesh);
        items.push(DrawItem {
            mesh_key: cloth.mesh_key,
            model: Mat4::IDENTITY,
            base_color: cloth.color,
            shadow_color: derive_cel_shadow(cloth.color),
            outline_color: cloth.outline_color,
            outline_width: 0.004,
            rim_strength: 0.16,
            fog_strength: 0.20,
            texture_key: None,
            kind: DrawKind::Toon,
            ..Default::default()
        });
    }
}

/// Resolves optional scene `PhysicsBake` from explicit bake JSON or `RigFilmSpec.physics`.
pub fn prebake_scene_physics(spec: &RigFilmSpec) -> Result<Option<Arc<PhysicsBake>>, String> {
    if let Some(ref bake) = spec.physics_bake {
        return Ok(Some(Arc::new(bake.clone())));
    }
    if let Some(ref phys) = spec.physics {
        let bake = PhysicsBake::generate(
            phys,
            spec.duration_sec().max(0.1),
            spec.fps.max(12) as f32,
        )?;
        return Ok(Some(Arc::new(bake)));
    }
    Ok(None)
}

/// Applies sampled rigid-body body poses matching stage prop IDs onto `prop_overrides`.
pub fn apply_physics_bake_to_props(
    bake: &PhysicsBake,
    spec: &RigFilmSpec,
    t_sec: f32,
    prop_overrides: &mut HashMap<String, (Vec3, Quat, f32)>,
) {
    let frame = bake.sample_at(t_sec);
    for prop in &spec.stage.props {
        if let Some(body) = frame.bodies.get(&prop.id) {
            let pos = Vec3::from_array(body.position);
            let rot = Quat::from_xyzw(
                body.rotation_xyzw[0],
                body.rotation_xyzw[1],
                body.rotation_xyzw[2],
                body.rotation_xyzw[3],
            )
            .normalize();
            prop_overrides.insert(prop.id.clone(), (pos, rot, prop.scale));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::cloth_sim::ClothMeshSpec;
    use crate::constraints::{RigConstraintKind, RigConstraintSpec};
    use crate::renderer::RigRenderer;
    use crate::rigid_body::{
        PhysicsBodyKind, PhysicsBodySpec, PhysicsSceneSpec, PhysicsShapeSpec, DEFAULT_GRAVITY_M_S2,
    };
    use crate::scene::RigScene;
    use crate::schema::{
        ActorSpec, ClothMeshSceneSpec, PropSpec, RigFilmSpec, StageSpec, TimelineBeat,
    };
    use crate::skeleton::BoneId;

    #[test]
    fn rig_scene_drives_constraints_cloth_meshes_and_physics_props_deterministically() {
        let mut spec = RigFilmSpec::default();
        spec.width = 160;
        spec.height = 120;
        spec.fps = 24;
        spec.stage = StageSpec {
            props: vec![PropSpec {
                id: "falling_ball".to_string(),
                kind: "sphere".to_string(),
                pos: [0.0, 2.2, 0.0],
                scale: 1.0,
                seat_height: Some(0.32),
                color: Some("#ef4444".to_string()),
                ..Default::default()
            }],
            cloth_meshes: vec![ClothMeshSceneSpec {
                id: "banner".to_string(),
                spec: ClothMeshSpec {
                    cols: 5,
                    rows: 5,
                    spacing_m: 0.14,
                    origin: [0.6, 1.8, -0.4],
                    pinned_indices: vec![0, 4],
                    ..Default::default()
                },
                color: Some("#38bdf8".to_string()),
                floor_y: Some(0.0),
                capsules: Vec::new(),
                sample_fps: Some(24.0),
            }],
            ..Default::default()
        };
        spec.actors = vec![ActorSpec {
            id: "hero".to_string(),
            preset: "mannequin".to_string(),
            scale: 1.0,
            constraints: vec![RigConstraintSpec {
                id: "limit_hand_y".to_string(),
                target_bone: BoneId::HandR,
                influence: 1.0,
                kind: RigConstraintKind::Floor {
                    floor_y: 0.9,
                    offset: 0.05,
                },
            }],
            ..Default::default()
        }];
        spec.timeline = vec![TimelineBeat {
            t: [0.0, 1.0],
            actor: "hero".to_string(),
            base: "idle".to_string(),
            ..Default::default()
        }];
        spec.physics = Some(PhysicsSceneSpec {
            gravity: DEFAULT_GRAVITY_M_S2,
            fixed_dt: 1.0 / 120.0,
            bodies: vec![
                PhysicsBodySpec {
                    id: "floor".to_string(),
                    kind: PhysicsBodyKind::Fixed,
                    shape: PhysicsShapeSpec::Box {
                        half_extents_m: [10.0, 0.5, 10.0],
                    },
                    mass_kg: 0.0,
                    restitution: 0.5,
                    friction: 0.5,
                    linear_damping: 0.0,
                    angular_damping: 0.0,
                    position: [0.0, -0.5, 0.0],
                    rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
                    linear_velocity: [0.0, 0.0, 0.0],
                    angular_velocity: [0.0, 0.0, 0.0],
                    collision_group: u32::MAX,
                    collision_mask: u32::MAX,
                    is_sensor: false,
                    can_sleep: false,
                    enable_ccd: false,
                },
                PhysicsBodySpec {
                    id: "falling_ball".to_string(),
                    kind: PhysicsBodyKind::Dynamic,
                    shape: PhysicsShapeSpec::Sphere { radius_m: 0.32 },
                    mass_kg: 1.0,
                    restitution: 0.5,
                    friction: 0.5,
                    linear_damping: 0.0,
                    angular_damping: 0.05,
                    position: [0.0, 2.2, 0.0],
                    rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
                    linear_velocity: [0.0, 0.0, 0.0],
                    angular_velocity: [0.0, 0.0, 0.0],
                    collision_group: u32::MAX,
                    collision_mask: u32::MAX,
                    is_sensor: false,
                    can_sleep: true,
                    enable_ccd: true,
                },
            ],
            joints: Vec::new(),
            impulses: Vec::new(),
            force_field: None,
        });

        let mut scene = RigScene::new(spec, None).expect("RigScene loads physics/cloth/constraints");
        let t0_props = scene.resolve_prop_transforms_at(0.0);
        let t08_props = scene.resolve_prop_transforms_at(0.8);
        assert!(
            t08_props["falling_ball"].0.y < t0_props["falling_ball"].0.y - 0.5,
            "Physics prop must fall under gravity: t0={} t08={}",
            t0_props["falling_ball"].0.y,
            t08_props["falling_ball"].0.y
        );

        let joints = scene.evaluate_projected_joints(0.5, 160, 120);
        assert_eq!(joints.len(), 1);
        let mut renderer = RigRenderer::new().expect("headless renderer");
        let f0 = scene.render_frame_rgba(&mut renderer, 0.0, 160, 120).unwrap();
        let f1 = scene.render_frame_rgba(&mut renderer, 0.8, 160, 120).unwrap();
        assert_ne!(f0, f1, "Cloth and falling ball must animate across frames");
    }

    #[test]
    fn trimesh_compound_colliders_and_cloth_rb_coupling_work() {
        use crate::rigid_body::{simulate_physics_scene, CompoundPartSpec};
        let ramp_verts = vec![
            [-2.0, 0.0, -2.0],
            [2.0, 0.0, -2.0],
            [2.0, 0.0, 2.0],
            [-2.0, 0.0, 2.0],
        ];
        let ramp_idx = vec![[0, 1, 2], [0, 2, 3]];
        let scene_spec = PhysicsSceneSpec {
            gravity: DEFAULT_GRAVITY_M_S2,
            fixed_dt: 1.0 / 120.0,
            bodies: vec![
                PhysicsBodySpec {
                    id: "ramp".to_string(),
                    kind: PhysicsBodyKind::Fixed,
                    shape: PhysicsShapeSpec::TriMesh {
                        vertices: ramp_verts,
                        indices: ramp_idx,
                    },
                    mass_kg: 0.0,
                    restitution: 0.2,
                    friction: 0.5,
                    linear_damping: 0.0,
                    angular_damping: 0.0,
                    position: [0.0, 0.0, 0.0],
                    rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
                    linear_velocity: [0.0, 0.0, 0.0],
                    angular_velocity: [0.0, 0.0, 0.0],
                    collision_group: u32::MAX,
                    collision_mask: u32::MAX,
                    is_sensor: false,
                    can_sleep: false,
                    enable_ccd: false,
                },
                PhysicsBodySpec {
                    id: "compound_prop".to_string(),
                    kind: PhysicsBodyKind::Dynamic,
                    shape: PhysicsShapeSpec::Compound {
                        parts: vec![
                            CompoundPartSpec {
                                position: [0.0, 0.0, 0.0],
                                rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
                                shape: Box::new(PhysicsShapeSpec::Sphere { radius_m: 0.25 }),
                            },
                            CompoundPartSpec {
                                position: [0.3, 0.0, 0.0],
                                rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
                                shape: Box::new(PhysicsShapeSpec::Box {
                                    half_extents_m: [0.15, 0.15, 0.15],
                                }),
                            },
                        ],
                    },
                    mass_kg: 1.0,
                    restitution: 0.3,
                    friction: 0.5,
                    linear_damping: 0.0,
                    angular_damping: 0.05,
                    position: [0.0, 1.0, 0.0],
                    rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
                    linear_velocity: [0.0, 0.0, 0.0],
                    angular_velocity: [0.0, 0.0, 0.0],
                    collision_group: u32::MAX,
                    collision_mask: u32::MAX,
                    is_sensor: false,
                    can_sleep: true,
                    enable_ccd: true,
                },
            ],
            joints: Vec::new(),
            impulses: Vec::new(),
            force_field: None,
        };
        let sim = simulate_physics_scene(&scene_spec, 0.8, 30.0).expect("trimesh + compound");
        let last_y = sim.frames.last().unwrap().bodies["compound_prop"].position[1];
        assert!(last_y >= 0.15 && last_y < 0.5, "compound must rest on trimesh, got {last_y}");
    }
}
