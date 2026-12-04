//! Composable Domain Builders (Part 9/19): building, tree, road, vehicle,
//! furniture, machine, primitive, and recursive composite evaluation.

use crate::mesh::MeshData;
use crate::parametric::forma_bridge::{forma_boolean, forma_mirror_mesh};
use crate::parametric::generator::{
    enforce_mesh_budget, GeneratorRegistry, ParametricFamily, ParametricGeneratorSpec, SeededRng,
    MAX_RECURSION_DEPTH,
};
use forma_core::boolean::BoolOp;
use crate::parametric::geometry_core::{
    extrude_profile, loft_profiles, merge_meshes, prim_box, prim_cone, prim_cylinder,
    prim_sphere, prim_torus, quat_from_euler_deg, revolve_profile, sample_catmull_rom,
    sweep_along_path, transform_mesh, Profile2d,
};
use crate::parametric::grammar::{apply_operators, facade_division, snap_to_floor};
use glam::{Mat4, Quat, Vec3};
use std::collections::BTreeSet;
use std::f32::consts::TAU;

pub fn evaluate_generator(
    spec: &ParametricGeneratorSpec,
    registry: &GeneratorRegistry,
) -> Result<MeshData, String> {
    registry.validate_graph(spec)?;
    let mut active = BTreeSet::new();
    eval_recursive(spec, registry, 0, &mut active)
}

fn eval_recursive(
    spec: &ParametricGeneratorSpec,
    registry: &GeneratorRegistry,
    depth: usize,
    active: &mut BTreeSet<String>,
) -> Result<MeshData, String> {
    if depth > MAX_RECURSION_DEPTH {
        return Err(format!(
            "[PERIKSA] generator '{}' exceeded MAX_RECURSION_DEPTH ({})",
            spec.id, MAX_RECURSION_DEPTH
        ));
    }
    if !active.insert(spec.id.clone()) {
        return Err(format!("[PERIKSA] cyclic generator '{}'", spec.id));
    }

    let mut rng = SeededRng::new(spec.seed);
    let mut parts = Vec::new();
    let base = match spec.family {
        ParametricFamily::Building => build_building(spec, &mut rng),
        ParametricFamily::Tree => build_tree(spec, &mut rng),
        ParametricFamily::Road => build_road(spec),
        ParametricFamily::Vehicle => build_vehicle(spec),
        ParametricFamily::Furniture => build_furniture(spec),
        ParametricFamily::Machine => build_machine(spec),
        ParametricFamily::Primitive => build_primitive(spec)?,
        ParametricFamily::Composite => MeshData {
            vertices: Vec::new(),
            indices: Vec::new(),
        },
    };
    if !base.vertices.is_empty() {
        parts.push(base);
    }

    for child in &spec.children {
        let child_spec = if let Some(ref inline) = child.inline {
            inline.as_ref()
        } else if let Some(ref rid) = child.ref_id {
            registry.get(rid).ok_or_else(|| {
                format!(
                    "[PERIKSA] generator '{}' unknown child '{}'",
                    spec.id, rid
                )
            })?
        } else {
            continue;
        };
        let cm = eval_recursive(child_spec, registry, depth + 1, active)?;
        let xf = Mat4::from_scale_rotation_translation(
            Vec3::from_array(child.scale),
            quat_from_euler_deg(child.rot_deg),
            Vec3::from_array(child.offset),
        );
        parts.push(transform_mesh(&cm, xf));
    }

    active.remove(&spec.id);
    let bool_op_kind = spec.param("booleanOp", 0.0).round() as i32;
    let merged = if bool_op_kind > 0 && parts.len() >= 2 {
        let op = match bool_op_kind {
            1 => BoolOp::Union,
            2 => BoolOp::Difference,
            3 => BoolOp::Intersect,
            other => {
                return Err(format!(
                    "[PERIKSA] UNSUPPORTED_CAPABILITY: unknown booleanOp {} on '{}'",
                    other, spec.id
                ));
            }
        };
        let mut acc = parts[0].clone();
        for tool in &parts[1..] {
            acc = forma_boolean(&acc, tool, op)?;
        }
        acc
    } else {
        merge_meshes(&parts)
    };
    let out = apply_operators(&spec.id, merged, &spec.operators)?;
    enforce_mesh_budget(&spec.id, &out)?;
    Ok(out)
}

fn build_profile_2d(spec: &ParametricGeneratorSpec, w: f32, d: f32) -> Profile2d {
    let kind = spec.param("profileKind", 0.0).round() as i32;
    let segs = (spec.param("segments", 16.0).round() as usize).clamp(3, 64);
    match kind {
        1 => Profile2d::circle((w.min(d) * 0.5).max(0.02), segs),
        2 => {
            let r = spec.param("cornerRadius", w.min(d) * 0.18).max(0.005);
            Profile2d::rounded_rect(w, d, r, (segs / 4).max(2))
        }
        3 => Profile2d::regular_polygon((w.min(d) * 0.5).max(0.02), segs.clamp(3, 16)),
        _ => Profile2d::rect(w, d),
    }
}

fn build_primitive(spec: &ParametricGeneratorSpec) -> Result<MeshData, String> {
    let d = spec.dimensions.unwrap_or([1.0, 1.0, 1.0]);
    let shape_kind = spec.param("shapeKind", 0.0).round() as i32;
    let segs = (spec.param("segments", 16.0).round() as u32).clamp(4, 64);
    let m = match shape_kind {
        0 => prim_box(d),
        1 => prim_sphere(d[0] * 0.5, (segs * 2 / 3).max(6), segs),
        2 => prim_cylinder(d[0] * 0.5, d[1], segs),
        3 => prim_cone(d[0] * 0.5, spec.param("topRadius", d[2] * 0.25), d[1], segs),
        4 => {
            let major_r = spec.param("majorR", (d[0].max(d[2]) * 0.35).max(0.05));
            let minor_r = spec.param("minorR", (d[1] * 0.25).max(0.02));
            let major_segs = (spec.param("majorSegs", 24.0).round() as usize).clamp(6, 64);
            let minor_segs = (spec.param("minorSegs", 12.0).round() as usize).clamp(4, 32);
            prim_torus(major_r, minor_r, major_segs, minor_segs)
        }
        5 => {
            // extrude_profile
            let prof = build_profile_2d(spec, d[0], d[2]);
            let height = spec.param("height", d[1]).max(0.01);
            extrude_profile(&prof, height)
        }
        6 => {
            // revolve_profile
            let r_bot = spec.param("rBottom", d[0] * 0.45).max(0.01);
            let r_mid = spec.param("rMid", d[0] * 0.32).max(0.01);
            let r_top = spec.param("rTop", d[2] * 0.40).max(0.01);
            let h = d[1].max(0.05);
            let prof = [(r_bot, 0.0), (r_mid, h * 0.5), (r_top, h)];
            revolve_profile(&prof, segs as usize)
        }
        7 => {
            // sweep_along_path
            let radius = spec.param("radius", (d[0].min(d[2]) * 0.2).max(0.02));
            let prof = Profile2d::circle(radius, (segs as usize).clamp(6, 32));
            let bend_x = spec.param("bendX", d[0] * 0.25);
            let bend_z = spec.param("bendZ", d[2] * 0.25);
            let path = sample_catmull_rom(
                &[
                    Vec3::ZERO,
                    Vec3::new(bend_x * 0.5, d[1] * 0.5, bend_z * 0.5),
                    Vec3::new(bend_x, d[1], bend_z),
                ],
                4,
            );
            sweep_along_path(&prof, &path, true)
        }
        8 => {
            // loft_profiles
            let base_prof = build_profile_2d(spec, d[0], d[2]);
            let mid_s = spec.param("midScale", 0.85).clamp(0.1, 3.0);
            let top_s = spec.param("topScale", 0.65).clamp(0.1, 3.0);
            let mid_prof = build_profile_2d(spec, d[0] * mid_s, d[2] * mid_s);
            let top_prof = build_profile_2d(spec, d[0] * top_s, d[2] * top_s);
            loft_profiles(
                &[
                    (&base_prof, Mat4::IDENTITY),
                    (&mid_prof, Mat4::from_translation(Vec3::new(0.0, d[1] * 0.5, 0.0))),
                    (&top_prof, Mat4::from_translation(Vec3::new(0.0, d[1], 0.0))),
                ],
                true,
            )
        }
        9 => {
            // facade_division
            let floor_h = spec.param("floorHeight", 3.0).max(0.5);
            let cols = (spec.param("cols", 3.0).round() as usize).clamp(1, 24);
            let floors = (spec.param("floors", 2.0).round() as usize).clamp(1, 32);
            let md = spec.param("mullionDepth", 0.12);
            let mw = spec.param("mullionWidth", 0.12);
            facade_division(d[0], floor_h, cols, floors, md, mw)
        }
        other => {
            return Err(format!(
                "[PERIKSA] UNSUPPORTED_CAPABILITY: unknown shapeKind {} on generator '{}'",
                other, spec.id
            ));
        }
    };
    Ok(snap_to_floor(&m, 0.0))
}

pub fn build_building(spec: &ParametricGeneratorSpec, rng: &mut SeededRng) -> MeshData {
    let d = spec.dimensions.unwrap_or([6.0, 7.0, 5.0]);
    let w = d[0].max(2.0);
    let depth = d[2].max(2.0);
    let floors = (spec.param("floors", 2.0).round() as usize).clamp(1, 16);
    let floor_h = spec.param("floorHeight", (d[1] / floors as f32).max(2.6));
    let total_h = floors as f32 * floor_h;
    let win_cols = (spec.param("windowCols", 3.0).round() as usize).clamp(1, 12);
    let roof_pitch = spec.param("roofPitchH", 1.2 + rng.range(0.0, 0.4));

    let mut parts = Vec::new();
    // Main volume
    let body = prim_box([w, total_h, depth]);
    parts.push(transform_mesh(
        &body,
        Mat4::from_translation(Vec3::new(0.0, total_h * 0.5, 0.0)),
    ));

    // Facade mullions front & back
    let facade = facade_division(w, floor_h, win_cols, floors, 0.10, 0.12);
    parts.push(transform_mesh(
        &facade,
        Mat4::from_translation(Vec3::new(0.0, 0.0, depth * 0.5)),
    ));
    parts.push(transform_mesh(
        &facade,
        Mat4::from_translation(Vec3::new(0.0, 0.0, -depth * 0.5)),
    ));

    // Door frame (2.1m high)
    let door_h = spec.param("doorHeight", 2.1).clamp(1.8, 2.6);
    let door_w = spec.param("doorWidth", 1.1).clamp(0.8, 2.0);
    let door = prim_box([door_w, door_h, 0.14]);
    parts.push(transform_mesh(
        &door,
        Mat4::from_translation(Vec3::new(0.0, door_h * 0.5, depth * 0.5 + 0.04)),
    ));

    // Pitched roof via loft
    let base_prof = Profile2d::rect(w + 0.4, depth + 0.4);
    let ridge_prof = Profile2d::rect(w + 0.4, 0.12);
    let roof = loft_profiles(
        &[
            (&base_prof, Mat4::from_translation(Vec3::new(0.0, total_h, 0.0))),
            (
                &ridge_prof,
                Mat4::from_translation(Vec3::new(0.0, total_h + roof_pitch, 0.0)),
            ),
        ],
        true,
    );
    parts.push(roof);
    snap_to_floor(&merge_meshes(&parts), 0.0)
}

pub fn build_tree(spec: &ParametricGeneratorSpec, rng: &mut SeededRng) -> MeshData {
    let h = spec.dimensions.map(|d| d[1]).unwrap_or(4.2).max(1.2);
    let trunk_r = spec.param("trunkRadius", 0.20).clamp(0.05, 0.8);
    let lean = spec.param("lean", 0.18) * rng.range(0.6, 1.3);
    let canopy_clusters = (spec.param("canopyClusters", 4.0).round() as usize).clamp(1, 8);

    let mut parts = Vec::new();
    let trunk_path = sample_catmull_rom(
        &[
            Vec3::ZERO,
            Vec3::new(lean * 0.4, h * 0.35, 0.0),
            Vec3::new(lean, h * 0.72, lean * 0.25),
        ],
        4,
    );
    let trunk = sweep_along_path(&Profile2d::circle(trunk_r, 8), &trunk_path, true);
    parts.push(trunk);

    let crown_center = *trunk_path.last().unwrap();
    let crown_r = spec.param("crownRadius", h * 0.32).max(0.4);
    for i in 0..canopy_clusters {
        let a = (i as f32 / canopy_clusters as f32) * TAU + rng.range(0.0, 0.4);
        let r_off = if i == 0 { 0.0 } else { crown_r * 0.55 };
        let y_off = if i == 0 { crown_r * 0.35 } else { rng.range(-0.2, 0.3) * crown_r };
        let lobe = prim_sphere(crown_r * if i == 0 { 0.85 } else { 0.65 }, 10, 12);
        parts.push(transform_mesh(
            &lobe,
            Mat4::from_translation(
                crown_center + Vec3::new(r_off * a.cos(), y_off, r_off * a.sin()),
            ),
        ));
    }
    snap_to_floor(&merge_meshes(&parts), 0.0)
}

pub fn build_road(spec: &ParametricGeneratorSpec) -> MeshData {
    let d = spec.dimensions.unwrap_or([4.0, 0.12, 16.0]);
    let w = d[0].max(1.5);
    let thick = d[1].max(0.05);
    let len = d[2].max(2.0);
    let mut parts = Vec::new();
    let slab = prim_box([w, thick, len]);
    parts.push(transform_mesh(
        &slab,
        Mat4::from_translation(Vec3::new(0.0, thick * 0.5, 0.0)),
    ));
    let curb = prim_box([0.22, thick * 1.8, len]);
    let curb_offset = transform_mesh(
        &curb,
        Mat4::from_translation(Vec3::new(w * 0.5 + 0.11, thick * 0.9, 0.0)),
    );
    parts.push(forma_mirror_mesh(&curb_offset, true, false, false).unwrap_or(curb_offset));
    snap_to_floor(&merge_meshes(&parts), 0.0)
}

pub fn build_vehicle(spec: &ParametricGeneratorSpec) -> MeshData {
    let d = spec.dimensions.unwrap_or([1.9, 1.4, 4.2]);
    let (w, h, l) = (d[0].max(1.0), d[1].max(0.8), d[2].max(2.0));
    let wheel_r = spec.param("wheelRadius", 0.34).clamp(0.15, 0.7);
    let mut parts = Vec::new();

    // Lower chassis
    let chassis = prim_box([w, h * 0.42, l]);
    parts.push(transform_mesh(
        &chassis,
        Mat4::from_translation(Vec3::new(0.0, wheel_r + h * 0.21, 0.0)),
    ));
    // Upper cabin
    let cabin = prim_box([w * 0.86, h * 0.38, l * 0.52]);
    parts.push(transform_mesh(
        &cabin,
        Mat4::from_translation(Vec3::new(0.0, wheel_r + h * 0.60, -l * 0.05)),
    ));
    // 4 wheels via shared revolve_profile (cross-domain reuse)
    let wheel_profile = [
        (0.01, -0.12),
        (wheel_r * 0.6, -0.12),
        (wheel_r, -0.09),
        (wheel_r, 0.09),
        (wheel_r * 0.6, 0.12),
        (0.01, 0.12),
    ];
    let wheel = transform_mesh(
        &revolve_profile(&wheel_profile, 16),
        Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2),
    );
    let front_wheel = transform_mesh(
        &wheel,
        Mat4::from_translation(Vec3::new(w * 0.48, wheel_r, l * 0.32)),
    );
    parts.push(forma_mirror_mesh(&front_wheel, true, false, true).unwrap_or(front_wheel));
    snap_to_floor(&merge_meshes(&parts), 0.0)
}

pub fn build_furniture(spec: &ParametricGeneratorSpec) -> MeshData {
    let d = spec.dimensions.unwrap_or([1.2, 0.76, 0.75]);
    let (w, h, depth) = (d[0].max(0.3), d[1].max(0.3), d[2].max(0.3));
    let leg_r = spec.param("legRadius", 0.035).clamp(0.015, 0.12);
    let top_t = spec.param("topThickness", 0.05).clamp(0.02, 0.15);
    let mut parts = Vec::new();

    let top = prim_box([w, top_t, depth]);
    parts.push(transform_mesh(
        &top,
        Mat4::from_translation(Vec3::new(0.0, h - top_t * 0.5, 0.0)),
    ));
    let leg = prim_cylinder(leg_r, h - top_t, 10);
    let leg_corner = transform_mesh(
        &leg,
        Mat4::from_translation(Vec3::new(w * 0.5 - leg_r * 2.0, 0.0, depth * 0.5 - leg_r * 2.0)),
    );
    parts.push(forma_mirror_mesh(&leg_corner, true, false, true).unwrap_or(leg_corner));
    snap_to_floor(&merge_meshes(&parts), 0.0)
}

pub fn build_machine(spec: &ParametricGeneratorSpec) -> MeshData {
    let d = spec.dimensions.unwrap_or([1.4, 1.2, 1.4]);
    let teeth = (spec.param("gearTeeth", 10.0).round() as usize).clamp(4, 24);
    let gear_r = (d[0].min(d[2]) * 0.38).max(0.2);
    let mut parts = Vec::new();

    // Base plate
    let base = prim_box([d[0], d[1] * 0.2, d[2]]);
    parts.push(transform_mesh(
        &base,
        Mat4::from_translation(Vec3::new(0.0, d[1] * 0.1, 0.0)),
    ));
    // Central shaft
    let shaft = prim_cylinder(gear_r * 0.32, d[1] * 0.8, 14);
    parts.push(transform_mesh(
        &shaft,
        Mat4::from_translation(Vec3::new(0.0, d[1] * 0.2, 0.0)),
    ));
    // Gear wheel + radial teeth
    let wheel = prim_cylinder(gear_r, 0.14, 18);
    let gear_y = d[1] * 0.65;
    parts.push(transform_mesh(&wheel, Mat4::from_translation(Vec3::new(0.0, gear_y, 0.0))));
    let tooth = prim_box([0.10, 0.14, gear_r * 0.35]);
    for i in 0..teeth {
        let a = (i as f32 / teeth as f32) * TAU;
        let xf = Mat4::from_rotation_translation(
            Quat::from_rotation_y(a),
            Vec3::new((gear_r + 0.05) * a.sin(), gear_y + 0.07, (gear_r + 0.05) * a.cos()),
        );
        parts.push(transform_mesh(&tooth, xf));
    }
    snap_to_floor(&merge_meshes(&parts), 0.0)
}
