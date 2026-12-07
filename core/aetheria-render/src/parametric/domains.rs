//! Forma-Backed Legacy Compatibility Evaluators for `RigFilmSpec` `ParametricGeneratorSpec` props.
//!
//! Evaluates legacy Building, Tree, Road, Vehicle, Furniture, Machine, Primitive, and Composite
//! descriptors directly on Forma `PolyMesh` kernels (`forma_core::primitives`, `curves`, `boolean`, `ops`),
//! converting once to Aetheria `MeshData` at the boundary. Retained strictly for backwards-compatible
//! `stage.rs` playback; all new universal 3D construction routes through
//! `aetheria_engine::studio::universal_construction` (`ConstructionIr -> Grammar -> Planner -> Forma`).

use crate::mesh::MeshData;
use crate::parametric::forma_bridge::{
    forma_transform_poly_mat4, mesh_data_to_poly_mesh, poly_mesh_to_mesh_data, quat_from_euler_deg,
    sample_catmull_rom, y_up_to_z_up, Profile2d,
};
use crate::parametric::generator::{
    enforce_mesh_budget, GeneratorRegistry, ParametricFamily, ParametricGeneratorSpec, SeededRng,
};
use crate::parametric::grammar::{apply_operators, facade_division_poly};
use forma_core::boolean::{boolean_op, BoolOp};
use forma_core::curves::make_sweep_advanced;
use forma_core::math::Vec3 as FVec3;
use forma_core::mesh::PolyMesh;
use forma_core::ops::mirror_mesh;
use forma_core::primitives::{
    make_box, make_cone, make_cylinder, make_extrude_2d, make_gear, make_loft, make_revolve,
    make_sphere, make_torus,
};
use glam::{Mat4, Vec3};

pub fn evaluate_generator(
    spec: &ParametricGeneratorSpec,
    registry: &GeneratorRegistry,
) -> Result<MeshData, String> {
    registry.validate_graph(spec)?;
    let mut rng = SeededRng::new(spec.seed);

    let poly = match spec.family {
        ParametricFamily::Building => build_building_poly(spec, &mut rng)?,
        ParametricFamily::Tree => build_tree_poly(spec, &mut rng)?,
        ParametricFamily::Road => build_road_poly(spec)?,
        ParametricFamily::Vehicle => build_vehicle_poly(spec)?,
        ParametricFamily::Furniture => build_furniture_poly(spec)?,
        ParametricFamily::Machine => build_machine_poly(spec)?,
        ParametricFamily::Primitive => build_primitive_poly(spec)?,
        ParametricFamily::Composite => evaluate_composite_poly(spec, registry)?,
    };

    let mesh = poly_mesh_to_mesh_data(&poly);
    let mut out = if spec.operators.is_empty() {
        mesh
    } else {
        apply_operators(&spec.id, mesh, &spec.operators)?
    };
    if spec.family != ParametricFamily::Composite && !spec.children.is_empty() {
        let base_poly = mesh_data_to_poly_mesh(&out);
        let combined = evaluate_composite_poly_with_base(spec, registry, Some(base_poly))?;
        out = poly_mesh_to_mesh_data(&combined);
    }
    enforce_mesh_budget(&spec.id, &out)?;
    Ok(out)
}

fn evaluate_composite_poly(
    spec: &ParametricGeneratorSpec,
    registry: &GeneratorRegistry,
) -> Result<PolyMesh, String> {
    evaluate_composite_poly_with_base(spec, registry, None)
}

fn evaluate_composite_poly_with_base(
    spec: &ParametricGeneratorSpec,
    registry: &GeneratorRegistry,
    base_poly: Option<PolyMesh>,
) -> Result<PolyMesh, String> {
    if spec.children.is_empty() && base_poly.is_none() {
        return Ok(PolyMesh::new());
    }
    let mut child_polys: Vec<PolyMesh> = Vec::with_capacity(spec.children.len() + 1);
    if let Some(base) = base_poly {
        child_polys.push(base);
    }
    for child in &spec.children {
        let sub_spec = if let Some(ref inline) = child.inline {
            inline.as_ref().clone()
        } else if let Some(ref rid) = child.ref_id {
            registry
                .get(rid)
                .ok_or_else(|| {
                    format!(
                        "[PERIKSA] generator '{}' missing child ref '{}'",
                        spec.id, rid
                    )
                })?
                .clone()
        } else {
            continue;
        };
        let sub_mesh = evaluate_generator(&sub_spec, registry)?;
        let mat = Mat4::from_scale_rotation_translation(
            Vec3::from_array(child.scale),
            quat_from_euler_deg(child.rot_deg),
            Vec3::from_array(child.offset),
        );
        let mut child_poly = mesh_data_to_poly_mesh(&sub_mesh);
        forma_transform_poly_mat4(&mut child_poly, mat);
        child_polys.push(child_poly);
    }

    if child_polys.is_empty() {
        return Ok(PolyMesh::new());
    }

    let bool_op_kind = spec.param("booleanOp", 0.0).round() as i32;
    if bool_op_kind > 0 && child_polys.len() >= 2 {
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
        let mut acc = child_polys.remove(0);
        for (idx, p) in child_polys.iter().enumerate() {
            acc = boolean_op(&acc, p, op, None, (idx as u32) + 2)
                .map_err(|e| format!("[PERIKSA] {e}"))?;
        }
        Ok(acc)
    } else {
        let mut acc = PolyMesh::new();
        for p in &child_polys {
            acc.append_mesh(p);
        }
        Ok(acc)
    }
}

fn ground_poly_at_z0(poly: &mut PolyMesh) {
    let bb = poly.aabb();
    if bb.is_valid() && bb.min.z.abs() > 1e-6 {
        poly.translate(FVec3::new(0.0, 0.0, -bb.min.z));
    }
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

fn build_primitive_poly(spec: &ParametricGeneratorSpec) -> Result<PolyMesh, String> {
    let d = spec.dimensions.unwrap_or([1.0, 1.0, 1.0]);
    let shape_kind = spec.param("shapeKind", 0.0).round() as i32;
    let segs = (spec.param("segments", 16.0).round() as usize).clamp(4, 64);
    let mut m = match shape_kind {
        0 => make_box(
            d[0].max(1e-4) as f64,
            d[2].max(1e-4) as f64,
            d[1].max(1e-4) as f64,
            1,
        ),
        1 => make_sphere(
            (d[0] * 0.5).max(0.01) as f64,
            (segs * 2 / 3).max(6),
            segs,
            1,
        ),
        2 => make_cylinder(
            (d[0] * 0.5).max(0.01) as f64,
            d[1].max(1e-4) as f64,
            segs,
            1,
        ),
        3 => make_cone(
            (d[0] * 0.5).max(0.01) as f64,
            spec.param("topRadius", d[2] * 0.25).max(0.0) as f64,
            d[1].max(1e-4) as f64,
            segs,
            1,
        ),
        4 => {
            let major_r = spec.param("majorR", (d[0].max(d[2]) * 0.35).max(0.05)) as f64;
            let minor_r = spec.param("minorR", (d[1] * 0.25).max(0.02)) as f64;
            let major_segs = (spec.param("majorSegs", 24.0).round() as usize).clamp(6, 64);
            let minor_segs = (spec.param("minorSegs", 12.0).round() as usize).clamp(4, 32);
            make_torus(major_r, minor_r, major_segs, minor_segs, 1)
        }
        5 => {
            // extrude_profile via forma_core::primitives::make_extrude_2d
            let prof = build_profile_2d(spec, d[0], d[2]);
            let height = spec.param("height", d[1]).max(0.01) as f64;
            make_extrude_2d(&prof.as_f64_pairs(), 0.0, height, 1)
                .map_err(|e| format!("[PERIKSA] {e}"))?
        }
        6 => {
            // revolve_profile via forma_core::primitives::make_revolve
            let r_bot = spec.param("rBottom", d[0] * 0.45).max(0.01) as f64;
            let r_mid = spec.param("rMid", d[0] * 0.32).max(0.01) as f64;
            let r_top = spec.param("rTop", d[2] * 0.40).max(0.01) as f64;
            let h = d[1].max(0.05) as f64;
            let prof = [
                (0.0, 0.0),
                (r_bot, 0.0),
                (r_mid, h * 0.5),
                (r_top, h),
                (0.0, h),
            ];
            make_revolve(&prof, segs.max(6), 1).map_err(|e| format!("[PERIKSA] {e}"))?
        }
        7 => {
            // sweep_along_path via forma_core::curves::make_sweep_advanced
            let default_r = (d[0].min(d[2]) * 0.10)
                .max(0.02)
                .min((d[1] * 0.16).max(0.02));
            let radius = spec.param("radius", default_r).max(0.01);
            let prof = Profile2d::circle(radius, segs.clamp(6, 32));
            let bend_x = spec.param("bendX", d[0] * 0.22);
            let bend_z = spec.param("bendZ", d[2] * 0.22);
            let ctrl = [
                Vec3::ZERO,
                Vec3::new(bend_x * 0.35, d[1] * 0.33, bend_z * 0.3),
                Vec3::new(bend_x * 0.85, d[1] * 0.68, bend_z * 0.75),
                Vec3::new(bend_x, d[1], bend_z),
            ];
            let path_z: Vec<FVec3> = sample_catmull_rom(&ctrl, 2)
                .into_iter()
                .map(|p| y_up_to_z_up(p.to_array()))
                .collect();
            make_sweep_advanced(&prof.as_f64_pairs(), &path_z, 1.0, 0.0, false, 1)
                .map_err(|e| format!("[PERIKSA] {e}"))?
        }
        8 => {
            // loft_profiles via forma_core::primitives::make_loft
            let base_prof = build_profile_2d(spec, d[0], d[2]).as_f64_pairs();
            let mid_s = spec.param("midScale", 0.85).clamp(0.1, 3.0);
            let top_s = spec.param("topScale", 0.65).clamp(0.1, 3.0);
            let mid_prof = build_profile_2d(spec, d[0] * mid_s, d[2] * mid_s).as_f64_pairs();
            let top_prof = build_profile_2d(spec, d[0] * top_s, d[2] * top_s).as_f64_pairs();
            let h = d[1].max(0.05) as f64;
            make_loft(
                &[(0.0, base_prof), (h * 0.5, mid_prof), (h, top_prof)],
                segs.max(8),
                1,
            )
            .map_err(|e| format!("[PERIKSA] {e}"))?
        }
        9 => {
            let floor_h = spec.param("floorHeight", 3.0).max(0.5);
            let cols = (spec.param("cols", 3.0).round() as usize).clamp(1, 24);
            let floors = (spec.param("floors", 2.0).round() as usize).clamp(1, 32);
            let md = spec.param("mullionDepth", 0.12);
            let mw = spec.param("mullionWidth", 0.12);
            facade_division_poly(d[0].max(0.5), floor_h, cols, floors, mw, md)?
        }
        other => {
            return Err(format!(
                "[PERIKSA] UNSUPPORTED_CAPABILITY: unknown shapeKind {} on generator '{}'",
                other, spec.id
            ));
        }
    };
    ground_poly_at_z0(&mut m);
    Ok(m)
}

fn build_building_poly(
    spec: &ParametricGeneratorSpec,
    rng: &mut SeededRng,
) -> Result<PolyMesh, String> {
    let d = spec.dimensions.unwrap_or([6.0, 7.0, 5.0]);
    let w = d[0].max(2.0) as f64;
    let depth = d[2].max(2.0) as f64;
    let floors = (spec.param("floors", 2.0).round() as usize).clamp(1, 16);
    let floor_h = spec.param("floorHeight", (d[1] / floors as f32).max(2.6)) as f64;
    let total_h = floors as f64 * floor_h;
    let win_cols = (spec.param("windowCols", 3.0).round() as usize).clamp(1, 12);
    let roof_pitch = spec.param("roofPitchH", 1.2 + rng.range(0.0, 0.4)) as f64;

    let mut acc = PolyMesh::new();

    // Main block grounded at Z = 0
    let mut body = make_box(w, depth, total_h, 1);
    body.translate(FVec3::new(0.0, 0.0, total_h * 0.5));
    acc.append_mesh(&body);

    // Front facade mullions (Aetheria +Z front = Forma -Y)
    let mut mullions =
        facade_division_poly(w as f32, floor_h as f32, win_cols, floors, 0.10, 0.10)?;
    mullions.translate(FVec3::new(0.0, -(depth * 0.5 + 0.02), 0.0));
    acc.append_mesh(&mullions);

    // Door frame centered on front facade
    let door_h = spec.param("doorHeight", 2.1).clamp(1.8, 2.6) as f64;
    let door_w = spec.param("doorWidth", 1.1).clamp(0.8, 2.0) as f64;
    let mut door = make_box(door_w, 0.14, door_h, 1);
    door.translate(FVec3::new(0.0, -(depth * 0.5 + 0.04), door_h * 0.5));
    acc.append_mesh(&door);

    // Pitched roof via Forma make_loft
    let base_prof = Profile2d::rect((w + 0.4) as f32, (depth + 0.4) as f32).as_f64_pairs();
    let ridge_prof = Profile2d::rect((w + 0.4) as f32, 0.12).as_f64_pairs();
    let roof = make_loft(
        &[(total_h, base_prof), (total_h + roof_pitch, ridge_prof)],
        16,
        1,
    )
    .map_err(|e| format!("[PERIKSA] {e}"))?;
    acc.append_mesh(&roof);

    ground_poly_at_z0(&mut acc);
    Ok(acc)
}

pub fn build_building(
    spec: &ParametricGeneratorSpec,
    rng: &mut SeededRng,
) -> Result<MeshData, String> {
    build_building_poly(spec, rng).map(|p| poly_mesh_to_mesh_data(&p))
}

fn build_tree_poly(
    spec: &ParametricGeneratorSpec,
    rng: &mut SeededRng,
) -> Result<PolyMesh, String> {
    let h = spec.dimensions.map(|d| d[1]).unwrap_or(4.2).max(1.2);
    let trunk_r = spec.param("trunkRadius", 0.20).clamp(0.05, 0.8);
    let lean = spec.param("lean", 0.18) * rng.range(0.6, 1.3);
    let canopy_clusters = (spec.param("canopyClusters", 4.0).round() as usize).clamp(1, 8);

    let trunk_ctrl = [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(lean * 0.5, h * 0.35, 0.0),
        Vec3::new(lean, h * 0.72, lean * 0.3),
    ];
    let path_z: Vec<FVec3> = sample_catmull_rom(&trunk_ctrl, 4)
        .into_iter()
        .map(|p| y_up_to_z_up(p.to_array()))
        .collect();
    let mut acc = make_sweep_advanced(
        &Profile2d::circle(trunk_r, 8).as_f64_pairs(),
        &path_z,
        0.55,
        0.0,
        false,
        1,
    )
    .map_err(|e| format!("[PERIKSA] {e}"))?;

    let crown_r = spec.param("crownRadius", h * 0.32).max(0.4) as f64;
    for i in 0..canopy_clusters {
        let ang = (i as f64 / canopy_clusters.max(1) as f64) * std::f64::consts::TAU;
        let ox = if i == 0 {
            0.0
        } else {
            ang.cos() * crown_r * 0.62
        };
        let oz = if i == 0 {
            0.0
        } else {
            ang.sin() * crown_r * 0.62
        };
        let oy = if i == 0 { h as f64 * 0.14 } else { 0.0 };
        let mut lobe = make_sphere(crown_r * if i == 0 { 0.85 } else { 0.65 }, 10, 12, 1);
        lobe.translate(FVec3::new(
            lean as f64 + ox,
            -(lean as f64 * 0.3 + oz),
            h as f64 * 0.72 + oy,
        ));
        acc.append_mesh(&lobe);
    }

    ground_poly_at_z0(&mut acc);
    Ok(acc)
}

pub fn build_tree(spec: &ParametricGeneratorSpec, rng: &mut SeededRng) -> Result<MeshData, String> {
    build_tree_poly(spec, rng).map(|p| poly_mesh_to_mesh_data(&p))
}

fn build_road_poly(spec: &ParametricGeneratorSpec) -> Result<PolyMesh, String> {
    let d = spec.dimensions.unwrap_or([4.0, 0.12, 16.0]);
    let w = d[0].max(1.5) as f64;
    let thick = d[1].max(0.05) as f64;
    let len = d[2].max(2.0) as f64;

    let mut acc = make_box(w, len, thick, 1);
    acc.translate(FVec3::new(0.0, 0.0, thick * 0.5));

    let mut curb = make_box(0.22, len, thick * 1.8, 1);
    curb.translate(FVec3::new(w * 0.5 + 0.12, 0.0, thick * 0.9));
    let curb_mir = mirror_mesh(&curb, 'x', false, 2).map_err(|e| format!("[PERIKSA] {e}"))?;
    acc.append_mesh(&curb);
    acc.append_mesh(&curb_mir);

    ground_poly_at_z0(&mut acc);
    Ok(acc)
}

pub fn build_road(spec: &ParametricGeneratorSpec) -> Result<MeshData, String> {
    build_road_poly(spec).map(|p| poly_mesh_to_mesh_data(&p))
}

fn build_vehicle_poly(spec: &ParametricGeneratorSpec) -> Result<PolyMesh, String> {
    let d = spec.dimensions.unwrap_or([1.9, 1.4, 4.2]);
    let (w, h, l) = (
        d[0].max(1.0) as f64,
        d[1].max(0.8) as f64,
        d[2].max(2.0) as f64,
    );
    let wheel_r = spec.param("wheelRadius", 0.34).clamp(0.15, 0.7) as f64;

    let mut acc = PolyMesh::new();

    let mut chassis = make_box(w, l, h * 0.42, 1);
    chassis.translate(FVec3::new(0.0, 0.0, wheel_r + h * 0.21));
    acc.append_mesh(&chassis);

    let mut cabin = make_box(w * 0.86, l * 0.52, h * 0.38, 1);
    cabin.translate(FVec3::new(0.0, l * 0.06, wheel_r + h * 0.42 + h * 0.19));
    acc.append_mesh(&cabin);

    // 4 wheels via Forma make_revolve + mirror_mesh (X & Y in Forma Z-up)
    let wheel_profile = [
        (0.0, -0.11),
        (wheel_r * 0.95, -0.11),
        (wheel_r, -0.06),
        (wheel_r, 0.06),
        (wheel_r * 0.95, 0.11),
        (0.0, 0.11),
    ];
    let mut wheel_fl = make_revolve(&wheel_profile, 16, 1).map_err(|e| format!("[PERIKSA] {e}"))?;
    wheel_fl.rotate_deg(0.0, 90.0, 0.0);
    wheel_fl.translate(FVec3::new(w * 0.46, -(l * 0.32), wheel_r));

    let wheel_fr = mirror_mesh(&wheel_fl, 'x', false, 2).map_err(|e| format!("[PERIKSA] {e}"))?;
    let mut front_pair = wheel_fl;
    front_pair.append_mesh(&wheel_fr);
    let rear_pair =
        mirror_mesh(&front_pair, 'y', false, 2).map_err(|e| format!("[PERIKSA] {e}"))?;
    acc.append_mesh(&front_pair);
    acc.append_mesh(&rear_pair);

    ground_poly_at_z0(&mut acc);
    Ok(acc)
}

pub fn build_vehicle(spec: &ParametricGeneratorSpec) -> Result<MeshData, String> {
    build_vehicle_poly(spec).map(|p| poly_mesh_to_mesh_data(&p))
}

fn build_furniture_poly(spec: &ParametricGeneratorSpec) -> Result<PolyMesh, String> {
    let d = spec.dimensions.unwrap_or([1.2, 0.76, 0.75]);
    let (w, h, depth) = (
        d[0].max(0.3) as f64,
        d[1].max(0.3) as f64,
        d[2].max(0.3) as f64,
    );
    let leg_r = spec.param("legRadius", 0.035).clamp(0.015, 0.12) as f64;
    let top_t = spec.param("topThickness", 0.05).clamp(0.02, 0.15) as f64;

    let mut acc = PolyMesh::new();
    let mut top = make_box(w, depth, top_t, 1);
    top.translate(FVec3::new(0.0, 0.0, h - top_t * 0.5));
    acc.append_mesh(&top);

    let leg_h = h - top_t;
    let mut leg = make_cylinder(leg_r, leg_h, 10, 1);
    leg.translate(FVec3::new(
        w * 0.44 - leg_r,
        -(depth * 0.44 - leg_r),
        leg_h * 0.5,
    ));
    let leg_x = mirror_mesh(&leg, 'x', false, 2).map_err(|e| format!("[PERIKSA] {e}"))?;
    let mut front_pair = leg;
    front_pair.append_mesh(&leg_x);
    let back_pair =
        mirror_mesh(&front_pair, 'y', false, 2).map_err(|e| format!("[PERIKSA] {e}"))?;
    acc.append_mesh(&front_pair);
    acc.append_mesh(&back_pair);

    ground_poly_at_z0(&mut acc);
    Ok(acc)
}

pub fn build_furniture(spec: &ParametricGeneratorSpec) -> Result<MeshData, String> {
    build_furniture_poly(spec).map(|p| poly_mesh_to_mesh_data(&p))
}

fn build_machine_poly(spec: &ParametricGeneratorSpec) -> Result<PolyMesh, String> {
    let d = spec.dimensions.unwrap_or([1.4, 1.2, 1.4]);
    let teeth = (spec.param("gearTeeth", 10.0).round() as usize).clamp(4, 24);
    let gear_r = (d[0].min(d[2]) * 0.38).max(0.2) as f64;

    let mut acc = PolyMesh::new();

    let mut base = make_box(
        d[0].max(0.2) as f64,
        d[2].max(0.2) as f64,
        (d[1] * 0.2).max(0.05) as f64,
        1,
    );
    base.translate(FVec3::new(0.0, 0.0, (d[1] * 0.1) as f64));
    acc.append_mesh(&base);

    let mut shaft = make_cylinder(gear_r * 0.32, (d[1] * 0.8).max(0.1) as f64, 14, 1);
    shaft.translate(FVec3::new(0.0, 0.0, (d[1] * 0.5) as f64));
    acc.append_mesh(&shaft);

    // Involute gear directly from Forma primitives::make_gear (zero manual tooth loop)
    let module = (gear_r * 2.0) / (teeth as f64);
    let mut gear = make_gear(teeth, module, 0.14, 20.0, gear_r * 0.28, 1)
        .map_err(|e| format!("[PERIKSA] {e}"))?;
    gear.translate(FVec3::new(0.0, 0.0, (d[1] * 0.65) as f64));
    acc.append_mesh(&gear);

    ground_poly_at_z0(&mut acc);
    Ok(acc)
}

pub fn build_machine(spec: &ParametricGeneratorSpec) -> Result<MeshData, String> {
    build_machine_poly(spec).map(|p| poly_mesh_to_mesh_data(&p))
}
