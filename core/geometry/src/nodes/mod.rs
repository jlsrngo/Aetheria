//! Procedural Geometry Nodes DAG & Field Evaluator (`geometry::nodes`).
//!
//! Mirrors the field model of `source/blender/nodes/geometry` & `functions`
//! on top of [`crate::core::PolyMesh`]:
//! - Typed node sockets (`Mesh`, `Points`, `Curve`, `Instances`)
//! - Declarative per-point/vertex `FieldExpr` evaluator (`Position`, `Index`, `HashNoise`, `SinWave`, math ops)
//! - Deterministic evaluation with cycle rejection (`[CHECK]`) and instance realization (`RealizeInstances` / `JoinGeometry`).
//!
//! Layout (parity G38, one feature per file): scalar/vector/color/rotation
//! field expressions in their own modules, mesh/curve topology maps in
//! `topology`/`curve`, graph values in `value`, and the node enum + DAG
//! dispatch/evaluation in `graph`. Public paths stay stable via the
//! re-exports below.

pub mod blosc;
pub mod color_field;
pub mod curve;
pub mod eval_attribute;
pub mod eval_bundle;
pub mod eval_curve;
pub mod eval_gp;
pub mod eval_mesh;
pub mod eval_points;
pub mod eval_primitives;
pub mod eval_sim;
pub mod eval_volume;
pub mod field;
pub mod geometry_set_ops;
pub mod graph;
pub mod hair;
pub mod io_formats;
pub mod openvdb;
pub mod points_primitive;
pub mod rotation_field;
pub mod set_mesh_normal;
pub mod function_ops;
pub mod spatial;
pub mod topology;
pub mod value;
pub mod vector_field;

pub use color_field::ColorFieldExpr;
pub use curve::{curve_handle_type_code, CurveSplineType, CurveTopology};
pub use field::{FieldContext, FieldExpr};
pub use geometry_set_ops::{
    delete_geometry_faces, distribute_points_on_faces_to_pointcloud, evaluate_at_index,
    evaluate_color_on_domain, evaluate_on_domain, evaluate_rotation_on_domain,
    evaluate_vector_on_domain, sample_index, set_position_on_mesh, store_named_attribute,
    transfer_attribute,
};
pub use graph::{GeoNodeKind, GeometryNodeGraph};
pub use hair::{
    apply_hair_modifier, brush_add, brush_comb, brush_cut, brush_delete, brush_density,
    brush_falloff, brush_grow_shrink, brush_pinch, brush_puff, brush_selection_paint, brush_slide, brush_smooth,
    brush_snake_hook, clamp_hair_length, closest_point_on_mesh, comb_hair_direction,
    distribute_hair_roots, hair_modifier_op_names, hair_strands_to_tube_mesh, interpolate_hair_curves,
    mirror_hair_x, scale_hair_length, smooth_hair, straighten_hair, HairCurveSet, HairInterpolateParams,
    HairModifierOp, HairProfileKind, HairStrand,
};
pub use rotation_field::RotationFieldExpr;
pub use topology::MeshTopology;
pub use value::{
    attributed_curve_value, GeoGpStroke, GeoGreasePencil, GeoInstance, GeoValue, ImageInfoData,
    PointSample,
};
pub use vector_field::VectorFieldExpr;

pub(crate) use curve::{
    arc_points, curve_int_attribute, fillet_polyline, resolve_curve_handles, sample_attributed_curve,
    subdivide_polyline, trim_polyline,
};
pub(crate) use field::hash_unit_f64;
pub(crate) use graph::distribute_points_on_mesh;
pub(crate) use topology::{
    compute_island_ids, compute_neighbor_info, face_centroid_normal, vertex_normals,
};

#[cfg(test)]
mod tests;
