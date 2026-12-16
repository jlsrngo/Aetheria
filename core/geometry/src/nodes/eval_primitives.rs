//! Geometry node evaluation: eval_primitives nodes (`geometry::nodes::eval_primitives`, parity G38 split).
//! Extracted arm bodies from `GeometryNodeGraph::eval_node`; dispatch stays in `graph.rs`.

use super::graph::{GeometryNodeGraph, MeshCircleFillType};
use super::*;

use crate::core::math::Vec3;
use crate::core::PolyMesh;
use smallvec::smallvec;
use std::collections::{BTreeMap, BTreeSet};


pub(super) fn eval_grid(
    _graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::Grid {
        size_x,
        size_y,
        verts_x,
        verts_y,
    } = kind
    else {
        unreachable!()
    };
    // Audit F32 residual: flat UV-mapped plane (was a thick sheet
    // solid without UVs; Blender Grid has no thickness).
    let nx = (*verts_x).clamp(2, 128);
    let ny = (*verts_y).clamp(2, 128);
    let mut mesh = PolyMesh::new();
    for iy in 0..ny {
        let v = (iy as f64 / (ny - 1) as f64) - 0.5;
        for ix in 0..nx {
            let u = (ix as f64 / (nx - 1) as f64) - 0.5;
            mesh.add_vert(Vec3::new(u * size_x.max(1e-3), v * size_y.max(1e-3), 0.0));
        }
    }
    for iy in 0..ny - 1 {
        for ix in 0..nx - 1 {
            let a = iy * nx + ix;
            let fi = mesh.add_face(smallvec![a, a + 1, a + nx + 1, a + nx], 1, None);
            let (u0, u1) = (
                ix as f32 / (nx - 1) as f32,
                (ix + 1) as f32 / (nx - 1) as f32,
            );
            let (v0, v1) = (
                iy as f32 / (ny - 1) as f32,
                (iy + 1) as f32 / (ny - 1) as f32,
            );
            mesh.faces[fi].uvs = vec![[u0, v0], [u1, v0], [u1, v1], [u0, v1]];
        }
    }
    Ok(GeoValue::Mesh(mesh))
}

pub(super) fn eval_cube(
    _graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::Cube { sx, sy, sz } = kind else { unreachable!() };
    // Audit F35 residual: cube primitive emits UVs via kernel calc_uvs.
    Ok(GeoValue::Mesh(crate::core::primitives::make_box_ex(
        *sx, *sy, *sz, true, 1,
    )?))
}

pub(super) fn eval_uv_sphere(
    _graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::UvSphere { radius,
                u_segs,
                v_segs, } = kind else { unreachable!() };
    Ok(GeoValue::Mesh(crate::core::primitives::make_sphere_ex(
        *radius, *u_segs, *v_segs, true, 1,
    )?))
}

pub(super) fn eval_line_curve(
    _graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::LineCurve { points } = kind else { unreachable!() };
    Ok(    {
                GeoValue::Curve(points.iter().map(|p| Vec3::new(p[0], p[1], p[2])).collect())
            })
}

pub(super) fn eval_curve_primitive_arc(
    _graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::CurvePrimitiveArc { center,
                start,
                end,
                resolution, } = kind else { unreachable!() };
    Ok(    GeoValue::Curve(arc_points(
                Vec3::new(center[0], center[1], center[2]),
                Vec3::new(start[0], start[1], start[2]),
                Vec3::new(end[0], end[1], end[2]),
                *resolution,
            )))
}

pub(super) fn eval_curve_primitive_circle(
    _graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::CurvePrimitiveCircle { radius, resolution } = kind else { unreachable!() };
    Ok(    {
                let res = (*resolution).clamp(3, 4096);
                GeoValue::Curve(
                    (0..res)
                        .map(|i| {
                            let a = std::f64::consts::TAU * i as f64 / res as f64;
                            Vec3::new(radius * a.cos(), radius * a.sin(), 0.0)
                        })
                        .collect(),
                )
            })
}

pub(super) fn eval_curve_primitive_star(
    _graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::CurvePrimitiveStar { inner_radius,
                outer_radius,
                points,
                resolution, } = kind else { unreachable!() };
    Ok(    {
                let spikes = (*points).clamp(2, 512);
                let per_spike = (*resolution).clamp(1, 64);
                let mut pts = Vec::new();
                let total_steps = spikes * 2 * per_spike;
                for i in 0..total_steps {
                    let phase = i as f64 / per_spike as f64; // 0..2*spikes
                    let sector = phase.floor() as usize % (spikes * 2);
                    let frac = phase - phase.floor();
                    let (r0, r1) = if sector % 2 == 0 {
                        (*outer_radius, *inner_radius)
                    } else {
                        (*inner_radius, *outer_radius)
                    };
                    let r = r0 + (r1 - r0) * frac;
                    let a = std::f64::consts::TAU * i as f64 / total_steps as f64;
                    pts.push(Vec3::new(r * a.cos(), r * a.sin(), 0.0));
                }
                GeoValue::Curve(pts)
            })
}

pub(super) fn eval_curve_primitive_spiral(
    _graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::CurvePrimitiveSpiral { start_radius,
                end_radius,
                rotations,
                steps, } = kind else { unreachable!() };
    Ok(    {
                let n = (*steps).clamp(2, 8192);
                GeoValue::Curve(
                    (0..=n)
                        .map(|i| {
                            let t = i as f64 / n as f64;
                            let a = std::f64::consts::TAU * rotations * t;
                            let r = start_radius + (end_radius - start_radius) * t;
                            Vec3::new(r * a.cos(), r * a.sin(), 0.0)
                        })
                        .collect(),
                )
            })
}

pub(super) fn eval_curve_primitive_bezier_segment(
    _graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::CurvePrimitiveBezierSegment {
        start,
        start_handle,
        end_handle,
        end,
        resolution,
    } = kind
    else {
        unreachable!()
    };
    let p0 = Vec3::new(start[0], start[1], start[2]);
    let h0 = Vec3::new(start_handle[0], start_handle[1], start_handle[2]);
    let h1 = Vec3::new(end_handle[0], end_handle[1], end_handle[2]);
    let p1 = Vec3::new(end[0], end[1], end[2]);
    let mut attributes = crate::core::attributes::GeometryAttributes::new();
    let res = (*resolution).clamp(1, 4096) as i64;
    attributes.attributes.insert(
        "resolution".into(),
        crate::core::attributes::NamedAttribute::new(
            "resolution",
            crate::core::attributes::AttributeDomain::Curve,
            crate::core::attributes::AttributeStorage::Int(vec![res]),
        ),
    );
    Ok(GeoValue::AttributedCurve {
        points: vec![p0, p1],
        handles_left: vec![p0, h1],
        handles_right: vec![h0, p1],
        spline_type: CurveSplineType::Bezier,
        attributes,
    })
}

pub(super) fn eval_curve_primitive_quadrilateral(
    _graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::CurvePrimitiveQuadrilateral { width, height } = kind else {
        unreachable!()
    };
    let hw = (width.abs() * 0.5).max(1e-6);
    let hh = (height.abs() * 0.5).max(1e-6);
    let points = vec![
        Vec3::new(-hw, -hh, 0.0),
        Vec3::new(hw, -hh, 0.0),
        Vec3::new(hw, hh, 0.0),
        Vec3::new(-hw, hh, 0.0),
    ];
    let mut attributes = crate::core::attributes::GeometryAttributes::new();
    attributes.attributes.insert(
        "cyclic".into(),
        crate::core::attributes::NamedAttribute::new(
            "cyclic",
            crate::core::attributes::AttributeDomain::Curve,
            crate::core::attributes::AttributeStorage::Bool(vec![true]),
        ),
    );
    Ok(GeoValue::AttributedCurve {
        handles_left: points.clone(),
        handles_right: points.clone(),
        points,
        spline_type: CurveSplineType::Poly,
        attributes,
    })
}

pub(super) fn eval_mesh_primitive_cone(
    _graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::MeshPrimitiveCone {
        radius_bottom,
        radius_top,
        depth,
        vertices,
        fill_type,
    } = kind
    else {
        unreachable!()
    };
    // Audit F33 residual: centered origin + fill-type caps via the
    // kernel cone constructor (was a base-anchored tube sweep).
    let (cap_ends, cap_tris) = match fill_type {
        MeshCircleFillType::None => (false, false),
        MeshCircleFillType::Ngon => (true, false),
        MeshCircleFillType::TriangleFan => (true, true),
    };
    Ok(GeoValue::Mesh(crate::core::primitives::make_cone_ex(
        *radius_bottom,
        *radius_top,
        *depth,
        (*vertices).clamp(3, 256),
        cap_ends,
        cap_tris,
        true,
        1,
    )?))
}

pub(super) fn eval_mesh_primitive_cylinder(
    _graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::MeshPrimitiveCylinder {
        radius,
        depth,
        vertices,
        fill_type,
    } = kind
    else {
        unreachable!()
    };
    let (cap_ends, cap_tris) = match fill_type {
        MeshCircleFillType::None => (false, false),
        MeshCircleFillType::Ngon => (true, false),
        MeshCircleFillType::TriangleFan => (true, true),
    };
    Ok(GeoValue::Mesh(crate::core::primitives::make_cone_ex(
        *radius,
        *radius,
        *depth,
        (*vertices).clamp(3, 256),
        cap_ends,
        cap_tris,
        true,
        1,
    )?))
}

pub(super) fn eval_mesh_primitive_ico_sphere(
    _graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::MeshPrimitiveIcoSphere { radius,
                subdivisions, } = kind else { unreachable!() };
    // Audit F35 residual: ico sphere emits spherical UVs via the
    // kernel primitive path (level = subdivisions + 1 iterations).
    Ok(GeoValue::Mesh(crate::core::ops::primitive_mesh_ex(
        "ico_sphere",
        *radius * 2.0,
        (*subdivisions).saturating_add(1),
        true,
        true,
        true,
        1,
    )?))
}

pub(super) fn eval_mesh_primitive_circle(
    _graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::MeshPrimitiveCircle {
        radius,
        vertices,
        fill_type,
    } = kind
    else {
        unreachable!()
    };
    // Audit F34 residual: honor Blender fill modes (default None =
    // ring only; previously always triangle fan).
    let segs = (*vertices).clamp(3, 4096);
    let mut mesh = PolyMesh::new();
    if matches!(fill_type, MeshCircleFillType::TriangleFan) {
        mesh.verts.push(Vec3::ZERO);
    }
    for i in 0..segs {
        let a = std::f64::consts::TAU * i as f64 / segs as f64;
        mesh.verts.push(Vec3::new(radius * a.cos(), radius * a.sin(), 0.0));
    }
    match fill_type {
        MeshCircleFillType::None => {}
        MeshCircleFillType::TriangleFan => {
            for i in 0..segs {
                let a = 1 + i;
                let b = 1 + (i + 1) % segs;
                mesh.add_face(smallvec![0, a, b], 1, None);
            }
        }
        MeshCircleFillType::Ngon => {
            let ring: smallvec::SmallVec<[usize; 4]> = (0..segs).collect();
            mesh.add_face(ring, 1, None);
        }
    }
    Ok(GeoValue::Mesh(mesh))
}

pub(super) fn eval_mesh_primitive_line(
    _graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::MeshPrimitiveLine { start, end, count } = kind else {
        unreachable!()
    };
    // Audit F34 residual: Mesh Line emits count points interpolated
    // start->end (bare mesh edges are not representable in PolyMesh,
    // so the result stays a point mesh as before).
    if *count == 0 {
        return Err("[CHECK] mesh primitive line count must be at least 1".into());
    }
    let s = Vec3::new(start[0], start[1], start[2]);
    let e = Vec3::new(end[0], end[1], end[2]);
    let mut mesh = PolyMesh::new();
    if *count == 1 {
        mesh.verts = vec![s];
    } else {
        mesh.verts = (0..*count)
            .map(|i| s + (e - s) * (i as f64 / (*count - 1) as f64))
            .collect();
    }
    Ok(GeoValue::Mesh(mesh))
}

pub(super) fn eval_curve_primitive_quadratic_bezier(
    _graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::CurvePrimitiveQuadraticBezier { start,
                handle,
                end,
                resolution, } = kind else { unreachable!() };
    // Audit F36 residual: return a single true Bezier segment
    // (converted cubic handles + resolution attribute, mirroring the
    // cubic segment node) instead of sampled polyline points labeled
    // Bezier. Star/circle cyclic markers remain a representation gap.
    let s = Vec3::new(start[0], start[1], start[2]);
    let h = Vec3::new(handle[0], handle[1], handle[2]);
    let e = Vec3::new(end[0], end[1], end[2]);
    // Quadratic -> cubic conversion: c1 = s + 2/3 (h-s), c2 = e + 2/3 (h-e).
    let c1 = s + (h - s) * (2.0 / 3.0);
    let c2 = e + (h - e) * (2.0 / 3.0);
    let mut attributes = crate::core::attributes::GeometryAttributes::new();
    let res = (*resolution).clamp(1, 4096) as i64;
    attributes.attributes.insert(
        "resolution".into(),
        crate::core::attributes::NamedAttribute::new(
            "resolution",
            crate::core::attributes::AttributeDomain::Curve,
            crate::core::attributes::AttributeStorage::Int(vec![res]),
        ),
    );
    Ok(GeoValue::AttributedCurve {
        points: vec![s, e],
        handles_left: vec![s, c2],
        handles_right: vec![c1, e],
        spline_type: CurveSplineType::Bezier,
        attributes,
    })
}
