//! Geometry node graph types, dispatch, and evaluation
//! (`geometry::nodes::graph`, parity G38 split): `GeoNodeKind`,
//! `GeometryNodeGraph`, and the deterministic DAG evaluator.

use super::field::default_one_f64;
use super::*;
use crate::core::attributes::GeometryAttributes;
use crate::core::math::Vec3;
use crate::core::PolyMesh;
use serde::{Deserialize, Serialize};
use smallvec::smallvec;
use std::collections::{BTreeMap, BTreeSet};

/// Fill mode for MeshPrimitiveCircle (Blender Mesh Circle
/// fill_type; audit F34). None (Blender default) emits the ring
/// only; TriangleFan is the legacy engine behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeshCircleFillType {
    #[default]
    None,
    TriangleFan,
    Ngon,
}

/// Procedural Geometry Nodes operator node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GeoNodeKind {
    Grid {
        size_x: f64,
        size_y: f64,
        verts_x: usize,
        verts_y: usize,
    },
    Cube {
        sx: f64,
        sy: f64,
        sz: f64,
    },
    UvSphere {
        radius: f64,
        u_segs: usize,
        v_segs: usize,
    },
    LineCurve {
        points: Vec<[f64; 3]>,
    },
    ExternalMesh {
        input_key: String,
    },
    Transform {
        input: String,
        #[serde(default)]
        translate: [f64; 3],
        #[serde(default)]
        rotate_deg: [f64; 3],
        #[serde(default = "default_unit_scale")]
        scale: [f64; 3],
    },
    Subdivide {
        input: String,
        levels: u8,
        #[serde(default)]
        crease_sharp: bool,
    },
    /// Linear/simple polygon subdivision without smoothing (Blender `Subdivide Mesh` node).
    SubdivideMesh {
        input: String,
        #[serde(default = "default_subdivide_mesh_level")]
        level: u8,
    },
    Solidify {
        input: String,
        thickness: f64,
        #[serde(default)]
        open_top: bool,
    },
    /// Bevels all edges of the input mesh (Blender Mesh Bevel node;
    /// edge-selection socket input is not modeled, so all edges bevel).
    MeshBevel {
        input: String,
        width: f64,
        #[serde(default = "default_bevel_segments")]
        segments: usize,
        #[serde(default = "default_bevel_profile")]
        profile: f64,
    },
    /// Splits vertices at sharp edges (Blender Edge Split node).
    EdgeSplit {
        input: String,
        #[serde(default = "default_edge_split_angle")]
        split_angle_deg: f64,
    },
    /// Dual mesh of a closed-manifold input (Blender Dual Mesh node).
    DualMesh {
        input: String,
    },
    /// Splits loose parts into instances (Blender Separate Components).
    SeparateComponents {
        input: String,
    },
    /// LSCM unwrap (Blender UV Unwrap node analogue).
    UvUnwrap {
        input: String,
        #[serde(default = "default_uv_unwrap_angle")]
        angle_deg: f64,
        #[serde(default = "default_uv_margin")]
        margin: f32,
    },
    /// Packs UV islands (Blender Pack UV Islands; scoped analogue via
    /// the kernel lightmap unwrap+pack pipeline).
    UvPackIslands {
        input: String,
        #[serde(default = "default_uv_margin")]
        margin: f32,
    },
    CurveToMesh {
        curve: String,
        radius: f64,
        #[serde(default = "default_one_f64")]
        tip_scale: f64,
        #[serde(default = "default_radial_segs")]
        radial_segs: usize,
        #[serde(default)]
        profile_curve: Option<String>,
        #[serde(default)]
        taper_curve: Option<String>,
    },
    /// Traces point-domain paths into curves (Blender Edge Paths to
    /// Curves; multiple paths are a `List` of `Curve` values here, a
    /// lone path stays a plain `Curve`).
    EdgePathsToCurves {
        mesh: String,
        #[serde(default)]
        start_field: Option<Box<FieldExpr>>,
        #[serde(default)]
        next_field: Option<Box<FieldExpr>>,
    },
    Boolean {
        a: String,
        b: String,
        op: String,
    },
    DistributePointsOnFaces {
        mesh: String,
        count: usize,
        #[serde(default)]
        seed: u64,
        #[serde(default)]
        density_field: Option<FieldExpr>,
    },
    InstanceOnPoints {
        points: String,
        instance: String,
        #[serde(default = "default_one_f64")]
        base_scale: f64,
        #[serde(default)]
        scale_field: Option<FieldExpr>,
        #[serde(default = "default_true_bool")]
        align_to_normal: bool,
        #[serde(default)]
        seed: u64,
    },
    RealizeInstances {
        instances: String,
    },
    JoinGeometry {
        inputs: Vec<String>,
    },
    SetMaterialColor {
        input: String,
        rgba: [f32; 4],
        #[serde(default)]
        metallic: f32,
        #[serde(default = "default_rough")]
        roughness: f32,
    },
    /// Displaces vertices along their normals by a scalar field (Blender Set Position).
    SetPosition {
        input: String,
        offset_field: Box<FieldExpr>,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    /// Deletes faces whose centroid selection field is > 0.5 (`invert` flips the test).
    DeleteGeometry {
        input: String,
        selection_field: Box<FieldExpr>,
        #[serde(default)]
        invert: bool,
    },
    /// Stores a field as a named mesh attribute (Blender Store Named Attribute).
    StoreNamedAttribute {
        input: String,
        name: String,
        /// `"point"`, `"face"`, or `"edge"`.
        domain: String,
        value_field: Box<FieldExpr>,
    },
    /// Resamples a curve polyline to `count` evenly spaced points.
    ResampleCurve { curve: String, count: usize },
    /// Converts a curve into point samples at its points.
    CurveToPoints { curve: String },
    /// Converts mesh vertices into point samples.
    MeshToPoints { mesh: String },
    /// Picks between two graph inputs by a constant switch.
    Switch {
        switch: bool,
        false_input: String,
        true_input: String,
    },
    /// Circular arc through start/end points around a center (Blender Curve Primitive Arc).
    CurvePrimitiveArc {
        center: [f64; 3],
        start: [f64; 3],
        end: [f64; 3],
        resolution: usize,
    },
    /// Closed circle curve (Blender Curve Primitive Circle).
    CurvePrimitiveCircle { radius: f64, resolution: usize },
    /// Star polygon curve alternating inner/outer radius (Blender Curve Primitive Star).
    CurvePrimitiveStar {
        inner_radius: f64,
        outer_radius: f64,
        points: usize,
        resolution: usize,
    },
    /// Spiral curve from start to end radius over whole rotations (Blender Curve Primitive Spiral).
    CurvePrimitiveSpiral {
        start_radius: f64,
        end_radius: f64,
        rotations: f64,
        steps: usize,
    },
    /// Cubic Bézier segment curve (Blender Curve Primitive Bezier Segment).
    CurvePrimitiveBezierSegment {
        start: [f64; 3],
        start_handle: [f64; 3],
        end_handle: [f64; 3],
        end: [f64; 3],
        resolution: usize,
    },
    /// Rectangle curve in XY plane (Blender Curve Primitive Quadrilateral).
    CurvePrimitiveQuadrilateral {
        width: f64,
        height: f64,
    },
    /// Filled mesh from a closed curve outline (Blender Fill Curve).
    FillCurve { curve: String },
    /// Rounds polyline corners (Blender Fillet Curve; radius is a
    /// float field evaluated once per spline).
    FilletCurve {
        curve: String,
        radius: Box<FieldExpr>,
    },
    /// Keeps the arc-length fraction `[start_u, end_u]` of a curve
    /// (Blender Trim Curve; start/end are float fields evaluated
    /// once per spline).
    TrimCurve {
        curve: String,
        start_u: Box<FieldExpr>,
        end_u: Box<FieldExpr>,
    },
    /// Reverses curve point order (Blender Reverse Curve).
    ReverseCurve { curve: String },
    /// Subdivides each curve segment into `cuts` pieces (Blender Subdivide Curve).
    /// Subdivides each curve segment into `cuts` parts from an int
    /// field evaluated once per spline (Blender Subdivide Curve).
    SubdivideCurve {
        curve: String,
        cuts: Box<FieldExpr>,
    },
    /// Assigns a material index from an int field evaluated per face
    /// (Blender Set Material Index).
    SetMaterial {
        input: String,
        material_index: Box<FieldExpr>,
    },
    /// Stores a field as the point-domain `id` attribute (Blender Set ID).
    SetId {
        input: String,
        id_field: Box<FieldExpr>,
    },
    /// Sets smooth/flat shading from a bool field evaluated per face
    /// (Blender Set Shade Smooth; mesh-global smooth angle applies
    /// only when the field is uniform over all faces).
    SetShadeSmooth {
        input: String,
        smooth: Box<FieldExpr>,
    },
    /// Converts point samples into a verts-only mesh (Blender Points to Vertices).
    PointsToVertices { points: String },
    /// Extrudes boundary edges along an offset vector (Blender Extrude Mesh, simplified).
    ExtrudeMesh {
        input: String,
        offset: [f64; 3],
    },
    /// Full-mode Extrude Mesh (`faces` | `edges` | `vertices`, `individual`, `selection_field`,
    /// `offset_scale`; Blender Extrude Mesh parity).
    ExtrudeMeshMode {
        input: String,
        #[serde(default)]
        offset: Option<[f64; 3]>,
        #[serde(default = "default_one_f64")]
        offset_scale: f64,
        #[serde(default)]
        mode: String,
        #[serde(default)]
        individual: bool,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    /// Deletes vertices by point selection field (Blender Delete Geometry, point domain).
    DeletePoints {
        input: String,
        selection_field: Box<FieldExpr>,
        #[serde(default)]
        invert: bool,
    },
    /// Cone primitive via tube sweep (Blender Mesh Primitive Cone).
    MeshPrimitiveCone {
        radius_bottom: f64,
        radius_top: f64,
        depth: f64,
        vertices: usize,
        #[serde(default = "default_fill_ngon")]
        fill_type: MeshCircleFillType,
    },
    /// Cylinder primitive via tube sweep (Blender Mesh Primitive Cylinder).
    MeshPrimitiveCylinder {
        radius: f64,
        depth: f64,
        vertices: usize,
        #[serde(default = "default_fill_ngon")]
        fill_type: MeshCircleFillType,
    },
    /// Renames a named attribute (Blender Rename Attribute).
    RenameAttribute {
        input: String,
        old_name: String,
        new_name: String,
    },
    /// Removes a named attribute (Blender Remove Attribute).
    RemoveAttribute { input: String, name: String },
    /// Laplacian-blurs a point Float attribute over mesh neighbors (Blender Blur Attribute).
    BlurAttribute {
        input: String,
        name: String,
        iterations: usize,
    },
    /// Interpolates a named attribute to another domain (Blender Evaluate on Domain).
    EvaluateOnDomain {
        input: String,
        attribute: String,
        domain: String,
    },
    /// Transfers a named attribute from a source graph input (Blender Transfer Attributes).
    TransferAttributeNode {
        input: String,
        source: String,
        attribute: String,
    },
    /// Gathers a Float attribute by per-element index field (Blender Sample Index).
    SampleIndexAttribute {
        input: String,
        source_attribute: String,
        dest_attribute: String,
        index_field: Box<FieldExpr>,
    },
    /// Evaluates a field on the same mesh at per-element indices and stores the
    /// result (Blender Evaluate at Index, materialized as an attribute).
    EvaluateAtIndex {
        input: String,
        dest_attribute: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        index_field: Box<FieldExpr>,
        value_field: Box<FieldExpr>,
        #[serde(default)]
        clamp: bool,
    },
    /// Evaluates a field on a separate source geometry at per-element indices
    /// and stores the result on the destination (Blender Sample Index).
    SampleIndex {
        input: String,
        geometry: String,
        dest_attribute: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        index_field: Box<FieldExpr>,
        value_field: Box<FieldExpr>,
        #[serde(default)]
        clamp: bool,
    },
    /// Stores a vector field as a Float3 named attribute (Blender Store Named Attribute, vector).
    StoreVectorAttribute {
        input: String,
        name: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        value_field: Box<VectorFieldExpr>,
    },
    /// Stores a color field as a Color named attribute (Blender Store Named Attribute, color).
    StoreColorAttribute {
        input: String,
        name: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        value_field: Box<ColorFieldExpr>,
    },
    /// Stores a rotation field as a Quaternion named attribute (Blender Store Named Attribute, rotation).
    StoreRotationAttribute {
        input: String,
        name: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        value_field: Box<RotationFieldExpr>,
    },
    /// Displaces vertices by a vector field (Blender Set Position vector offset).
    SetPositionVector {
        input: String,
        offset_field: Box<VectorFieldExpr>,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    /// Stores a vector field's X/Y/Z components as three Float attributes
    /// (Blender Separate Vector; a Scale socket field separates identically).
    SeparateVector {
        input: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        vector_field: Box<VectorFieldExpr>,
        dest_x: String,
        dest_y: String,
        dest_z: String,
    },
    /// Stores a vector built from three scalar fields as Float3
    /// (Blender Combine Vector / Combine XYZ; scale likewise).
    CombineVector {
        input: String,
        dest_attribute: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        x_field: Box<FieldExpr>,
        y_field: Box<FieldExpr>,
        z_field: Box<FieldExpr>,
    },
    /// Alias shape of SeparateVector for scale fields (Blender scales are Vector sockets).
    SeparateScale {
        input: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        vector_field: Box<VectorFieldExpr>,
        dest_x: String,
        dest_y: String,
        dest_z: String,
    },
    /// Alias shape of CombineVector for scale fields.
    CombineScale {
        input: String,
        dest_attribute: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        x_field: Box<FieldExpr>,
        y_field: Box<FieldExpr>,
        z_field: Box<FieldExpr>,
    },
    /// Stores a color field's RGBA channels as four Float attributes
    /// (Blender Separate Color; `mode` accepts only `"rgb"` — HSV/HSL are
    /// rejected with `[CHECK]` in this batch, documented simplification).
    SeparateColor {
        input: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        color_field: Box<ColorFieldExpr>,
        dest_r: String,
        dest_g: String,
        dest_b: String,
        dest_a: String,
        #[serde(default = "default_color_mode_rgb")]
        mode: String,
    },
    /// Stores a color built from scalar fields as Color
    /// (Blender Combine Color, RGB mode; alpha defaults to 1 when omitted).
    CombineColor {
        input: String,
        dest_attribute: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        red_field: Box<FieldExpr>,
        green_field: Box<FieldExpr>,
        blue_field: Box<FieldExpr>,
        #[serde(default)]
        alpha_field: Option<Box<FieldExpr>>,
    },
    /// Stores a rotation field's Euler XYZ components (radians) as three
    /// Float attributes (Blender Separate Rotation).
    SeparateRotation {
        input: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        rotation_field: Box<RotationFieldExpr>,
        dest_x: String,
        dest_y: String,
        dest_z: String,
    },
    /// Stores a rotation built from Euler XYZ scalar fields (radians) as
    /// Quaternion (Blender Combine Rotation).
    CombineRotation {
        input: String,
        dest_attribute: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        x_field: Box<FieldExpr>,
        y_field: Box<FieldExpr>,
        z_field: Box<FieldExpr>,
    },
    /// Stores a scalar field as a curve attribute (Blender Store Named Attribute
    /// on curves; `domain`: "point" or "curve"), parity G33.
    StoreCurveAttribute {
        curve: String,
        name: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        value_field: Box<FieldExpr>,
    },
    /// Sets per-point handle types ("free"/"auto"/"vector"/"align") for the
    /// left/right/both handles of selected points (Blender Set Curve Handle Type).
    SetCurveHandleType {
        curve: String,
        handle_type: String,
        #[serde(default = "default_handle_mode_both")]
        mode: String,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    /// Sets left or right handle positions from a vector field plus optional
    /// offset for selected points (Blender Set Curve Handles).
    SetCurveHandles {
        curve: String,
        mode: String,
        position_field: Box<VectorFieldExpr>,
        #[serde(default)]
        offset_field: Option<Box<VectorFieldExpr>>,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    /// Sets the spline type ("poly"/"bezier"/"nurbs") of the curve
    /// (Blender Spline Type node; single-spline selection in the curve domain).
    SetCurveSplineType {
        curve: String,
        spline_type: String,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    /// External Grease Pencil component injected by `evaluate_gp_with_inputs`.
    ExternalGreasePencil {
        input_key: String,
    },
    /// Converts a curve into a single-stroke or multi-stroke Grease Pencil (Blender Curves to Grease Pencil).
    CurvesToGreasePencil { curve: String },
    /// Deforms curves onto a surface mesh (Blender Deform Curves on
    /// Surface; Aetheria projects each point/handle to its closest
    /// surface point — Blender transfers via surface UV attachment +
    /// rest-position frames, which this graph value model does not
    /// carry, so closest-point projection is the scoped analogue).
    DeformCurvesOnSurface { curve: String, surface: String },
    /// Deforms curves rigidly in the closest surface triangle's orthonormal frame
    /// from `rest_surface` onto `deformed_surface` (Blender Deform Curves on Surface
    /// rest-frame follicle attachment parity).
    DeformCurvesOnSurfaceRest {
        curve: String,
        rest_surface: String,
        deformed_surface: String,
    },
    /// Image datablock reference by properties (scoped analogue of a
    /// Texture datablock socket source; pixel data is out of scope).
    ImageSource {
        name: String,
        width: u32,
        height: u32,
        #[serde(default = "default_image_depth")]
        depth: u32,
        #[serde(default)]
        has_alpha: bool,
        #[serde(default)]
        is_float: bool,
        #[serde(default)]
        is_hdr: bool,
        #[serde(default)]
        is_tiled: bool,
    },
    /// Image properties (Blender Image Info node).
    ImageInfo { image: String },
    /// Converts GP strokes into an `AttributedCurve` preserving per-point
    /// `radius`/`color`/`softness`/`draw_time` and per-stroke metadata so
    /// curve nodes (`SetCurveRadius`, `SetPosition`, etc.) round-trip cleanly
    /// back through `CurvesToGreasePencil`.
    GreasePencilToAttributedCurves {
        grease_pencil: String,
        #[serde(default)]
        all_strokes: bool,
    },
    /// Converts one GP stroke (`stroke_index`, default first) into a curve
    /// polyline (Blender Grease Pencil to Curves, single-stroke boundary).
    GreasePencilToCurves {
        grease_pencil: String,
        #[serde(default)]
        stroke_index: usize,
        /// Emit all strokes concatenated instead of one stroke.
        #[serde(default)]
        all_strokes: bool,
    },
    /// Sets GP stroke point colors (mode "stroke", per-point color/opacity
    /// fields) or fill color/opacity per stroke (mode "fill")
    /// (Blender Set Grease Pencil Color).
    SetGreasePencilColor {
        grease_pencil: String,
        #[serde(default = "default_gp_color_mode_stroke")]
        mode: String,
        color_field: Box<ColorFieldExpr>,
        #[serde(default)]
        opacity_field: Option<Box<FieldExpr>>,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    /// Sets per-stroke opacity from a field evaluated per stroke
    /// (Blender Set Grease Pencil Opacity equivalent).
    SetGreasePencilOpacity {
        grease_pencil: String,
        opacity_field: Box<FieldExpr>,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    /// Sets per-point softness from a point-domain field
    /// (Blender Set Grease Pencil Softness).
    SetGreasePencilSoftness {
        grease_pencil: String,
        softness_field: Box<FieldExpr>,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    /// Sets GP depth order: "layers_2d" (default order) or "location_3d"
    /// (Blender Set Grease Pencil Depth Mode).
    SetGreasePencilDepthMode {
        grease_pencil: String,
        mode: String,
    },
    /// Sets per-stroke visibility from a stroke-domain field (kernel D6).
    SetGreasePencilStrokeVisibility {
        grease_pencil: String,
        visibility_field: Box<FieldExpr>,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    /// Sets per-stroke fill id from a stroke-domain field (kernel D6).
    SetGreasePencilFillId {
        grease_pencil: String,
        fill_id_field: Box<FieldExpr>,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    /// Sets per-point draw time from a point-domain field (kernel D6).
    SetGreasePencilDrawTime {
        grease_pencil: String,
        draw_time_field: Box<FieldExpr>,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    /// Material info by index (kernel D6): outputs `material:<index>`
    /// (graph GP values carry no material table).
    GreasePencilMaterialInfo { material_index: usize },
    /// Keeps only strokes of one named layer (kernel D6).
    NamedLayerSelection {
        grease_pencil: String,
        layer_name: String,
    },
    /// Merges two GP values' strokes (kernel D6).
    MergeLayers {
        first: String,
        second: String,
    },
    /// Mean of a field over mesh points (Blender Field Average equivalent).
    FieldAverage { input: String, field: Box<FieldExpr> },
    /// Minimum of a field over mesh points.
    FieldMin { input: String, field: Box<FieldExpr> },
    /// Maximum of a field over mesh points.
    FieldMax { input: String, field: Box<FieldExpr> },
    /// Quadratic Bézier segment curve (Blender Curve Primitive Quadratic Bezier).
    CurvePrimitiveQuadraticBezier {
        start: [f64; 3],
        handle: [f64; 3],
        end: [f64; 3],
        resolution: usize,
    },
    /// Icosphere primitive (Blender Mesh Primitive Ico Sphere).
    MeshPrimitiveIcoSphere {
        radius: f64,
        subdivisions: usize,
    },
    /// Subdivided box primitive (Blender Mesh Primitive Cube).
    MeshPrimitiveCube {
        #[serde(default = "default_one_f64")]
        sx: f64,
        #[serde(default = "default_one_f64")]
        sy: f64,
        #[serde(default = "default_one_f64")]
        sz: f64,
        #[serde(default = "default_two_usize")]
        verts_x: usize,
        #[serde(default = "default_two_usize")]
        verts_y: usize,
        #[serde(default = "default_two_usize")]
        verts_z: usize,
    },
    /// Disc primitive: center fan mesh (Blender Mesh Primitive Circle).
    MeshPrimitiveCircle {
        radius: f64,
        vertices: usize,
        #[serde(default)]
        fill_type: MeshCircleFillType,
    },
    /// Single-edge line primitive (Blender Mesh Primitive Line).
    MeshPrimitiveLine {
        start: [f64; 3],
        end: [f64; 3],
        #[serde(default = "default_line_count")]
        count: usize,
    },
    /// Regular grid of points inside a mesh volume (Blender Distribute Points in Grid).
    DistributePointsInGrid {
        mesh: String,
        grid_resolution: [usize; 3],
    },
    /// Random points inside a mesh volume (Blender Distribute Points in Volume).
    DistributePointsInVolume {
        mesh: String,
        count: usize,
        seed: u64,
    },
    /// Connects point samples into a polyline curve (Blender Points to Curves).
    PointsToCurves { points: String },
    /// Extracts the longest boundary loop of a mesh as a curve (Blender Mesh to Curve).
    MeshToCurve { mesh: String },
    /// Wraps geometry as a single instance at the origin (Blender Geometry to Instance).
    GeometryToInstance { geometry: String },
    /// Voxelizes a mesh interior into a density volume (Blender Mesh to Volume).
    MeshToVolume { mesh: String, voxel_size: f64 },
    /// Extracts a mesh from a volume density threshold (Blender Volume to Mesh).
    VolumeToMesh { volume: String, threshold: f64 },
    /// Splats point samples into a density volume (Blender Points to Volume).
    PointsToVolume { points: String, voxel_size: f64 },
    /// Density volume of an analytic sphere SDF (Blender SDF Grid primitive equivalent).
    SdfSphereVolume {
        center: [f64; 3],
        radius: f64,
        voxel_size: f64,
        #[serde(default = "default_sdf_padding")]
        padding: f64,
    },
    /// Density volume of an analytic box SDF (Blender SDF Grid primitive equivalent).
    SdfBoxVolume {
        min: [f64; 3],
        max: [f64; 3],
        voxel_size: f64,
        #[serde(default = "default_sdf_padding")]
        padding: f64,
    },
    /// Selects start/end control points of a curve as bool attribute `"endpoint_selection"`
    /// (Blender Endpoint Selection node, §7 curve editing; sizes are
    /// int fields evaluated once per spline).
    EndpointSelection {
        curve: String,
        #[serde(default = "default_count_field")]
        start_size: Box<FieldExpr>,
        #[serde(default = "default_count_field")]
        end_size: Box<FieldExpr>,
    },
    /// Declarative procedural hair grooming on a scalp mesh (§5 hair parity):
    /// distributes guide roots, interpolates child curls, applies optional
    /// comb/smooth/straighten/length grooming, and emits tapered tube meshes.
    HairGroomCurves {
        scalp: String,
        #[serde(default = "default_hair_guides")]
        guide_count: usize,
        #[serde(default = "default_hair_points")]
        points_per_strand: usize,
        #[serde(default = "default_hair_len")]
        length: f64,
        #[serde(default = "default_hair_root_r")]
        root_radius: f64,
        #[serde(default = "default_hair_tip_r")]
        tip_radius: f64,
        #[serde(default)]
        children_per_guide: usize,
        #[serde(default)]
        curl_radius: f64,
        #[serde(default)]
        curl_turns_per_unit: f64,
        #[serde(default)]
        comb_dir: Option<[f64; 3]>,
        #[serde(default)]
        comb_strength: f64,
        #[serde(default)]
        smooth_iterations: usize,
        #[serde(default)]
        smooth_strength: f64,
        #[serde(default)]
        straighten_strength: f64,
        #[serde(default = "default_one_f64")]
        length_scale: f64,
        #[serde(default = "default_hair_radial")]
        radial_segments: usize,
        #[serde(default)]
        seed: u64,
    },
    /// Combines keyed node outputs into a `GeoValue::Bundle` (§1C).
    CombineBundle {
        entries: BTreeMap<String, String>,
    },
    /// Merges multiple bundles deterministically (later keys overwrite earlier, §1C).
    JoinBundle {
        bundles: Vec<String>,
    },
    /// Extracts one named entry out of a bundle (§1C).
    SeparateBundle {
        bundle: String,
        key: String,
    },
    /// Packs node outputs into an ordered `GeoValue::List` (§1C).
    CombineList {
        items: Vec<String>,
    },
    /// Indexes into a `GeoValue::List` (§1C).
    GetListItem {
        list: String,
        index: usize,
    },
    /// Captures a parameterized subgraph closure (§1C).
    Closure {
        input_param: String,
        body_nodes: BTreeMap<String, GeoNodeKind>,
        output_node: String,
    },
    /// Evaluates a closure with a supplied input value (§1C).
    EvaluateClosure {
        closure: String,
        input: String,
    },
    /// MacCormack semi-Lagrangian grid advection by constant velocity * dt (§1C, audit B6).
    GridAdvect {
        volume: String,
        velocity: [f64; 3],
        dt: f64,
    },
    /// Clamps grid voxel values to [min, max] (§1C).
    GridClip {
        volume: String,
        min: f32,
        max: f32,
    },
    /// Curl magnitude of a 3-component velocity grid tuple (§1C).
    GridCurl {
        vx: String,
        vy: String,
        vz: String,
    },
    /// Divergence of a 3-component velocity grid tuple (§1C).
    GridDivergence {
        vx: String,
        vy: String,
        vz: String,
    },
    /// Finite-difference spatial gradient along x|y|z|magnitude (§1C).
    GridGradient {
        volume: String,
        axis: String,
    },
    /// 6-neighbor discrete Laplacian of a scalar grid (§1C).
    GridLaplacian {
        volume: String,
    },
    /// Iterative 3x3x3 box-filter smoothing on a volume grid (§1C).
    GridMean {
        volume: String,
        #[serde(default = "default_one_usize")]
        iterations: usize,
    },
    /// 3x3x3 median filter on a volume grid (§1C).
    GridMedian {
        volume: String,
    },
    /// Iterative Jacobi Poisson solver `nabla^2 u = rhs` (§1C).
    GridPoisson {
        rhs: String,
        #[serde(default = "default_poisson_iters")]
        iterations: usize,
    },
    /// Zeroes voxels with `|v| < threshold` (§1C).
    GridPrune {
        volume: String,
        threshold: f32,
    },
    /// Morphological 6-neighbor max dilation (§1C).
    GridDilate {
        volume: String,
        #[serde(default = "default_one_usize")]
        iterations: usize,
    },
    /// Morphological 6-neighbor min erosion (§1C).
    GridErode {
        volume: String,
        #[serde(default = "default_one_usize")]
        iterations: usize,
    },
    /// Voxel-grid union/intersect/difference boolean (§1C).
    GridTopologyBoolean {
        a: String,
        b: String,
        op: String,
    },
    /// Trilinearly samples a volume grid at `position` -> `Float` (§1C).
    GridSample {
        volume: String,
        position: [f64; 3],
    },
    /// Counts active voxels (`|v| > 1e-6`) -> `Float` (§1C).
    GridVoxelInfo {
        volume: String,
    },
    /// Trilinearly resamples a volume grid to a target `voxel_size` (§1C).
    GridResample {
        volume: String,
        voxel_size: f64,
    },
    /// Elementwise volume math (`add|sub|mul|max|min|invert`, §1C).
    GridMath {
        a: String,
        #[serde(default)]
        b: Option<String>,
        op: String,
        #[serde(default)]
        scalar: f32,
    },
    // --- K-SIM17 sparse/SDF/PDE grid operators (remainder of the 28) ---
    /// Deactivate Voxels: zeroes cells with `|v| <= threshold`.
    GridDeactivate {
        volume: String,
        #[serde(default)]
        threshold: f32,
    },
    /// Grid to Points: active-cell centers as points.
    GridToPoints {
        volume: String,
        #[serde(default)]
        threshold: f32,
    },
    /// Volume Cube: dense cube grid filled with `value`.
    VolumeCube {
        center: [f64; 3],
        size: f64,
        voxel_size: f64,
        #[serde(default = "default_one_f32")]
        value: f32,
    },
    /// SDF boolean on volume grids (`union|min`, `intersect|max`, `difference|max(a,-b)`).
    SdfGridBoolean {
        a: String,
        b: String,
        op: String,
    },
    /// SDF offset: adds `offset` to every cell.
    SdfOffset {
        volume: String,
        offset: f64,
    },
    /// SDF fillet approximation: neighbor-mean blur passes scaled by radius.
    SdfFillet {
        volume: String,
        radius: f64,
    },
    /// SDF mean curvature `div(grad/|grad|)` per cell.
    SdfMeanCurvature {
        volume: String,
    },
    /// SDF mean (neighbor blur, SDF-named alias of GridMean).
    SdfMean {
        volume: String,
        #[serde(default = "default_one_usize")]
        iterations: usize,
    },
    /// SDF median (SDF-named alias of GridMedian).
    SdfMedian {
        volume: String,
    },
    /// SDF Laplacian (SDF-named alias of GridLaplacian).
    SdfLaplacian {
        volume: String,
    },
    /// Field to Grid: evaluates a scalar field at voxel centers.
    FieldToGrid {
        field: Box<FieldExpr>,
        voxel_size: f64,
        bounds_min: [f64; 3],
        bounds_max: [f64; 3],
    },
    /// Points to SDF Grid: unsigned distance to nearest point per cell.
    PointsToSdfGrid {
        points: String,
        voxel_size: f64,
        bounds_min: [f64; 3],
        bounds_max: [f64; 3],
    },
    /// Sample Grid Index: value at a voxel index -> Float.
    GridSampleIndex {
        volume: String,
        index: [i64; 3],
    },
    /// Set Grid Background: inactive (zero) cells take `background`.
    GridSetBackground {
        volume: String,
        background: f32,
    },
    /// Set Grid Transform: translates the grid origin.
    GridSetTransform {
        volume: String,
        translate: [f64; 3],
    },
    /// Rasterize Points: stamps density within `radius` of points.
    RasterizePoints {
        points: String,
        voxel_size: f64,
        radius: f64,
        bounds_min: [f64; 3],
        bounds_max: [f64; 3],
    },
    /// Multi-step stateful simulation feedback zone (§1C).
    SimulationZone {
        initial: String,
        step_nodes: BTreeMap<String, GeoNodeKind>,
        state_param: String,
        step_output: String,
        steps: usize,
        dt: f64,
        /// K-SIM16 Skip: execute the step body every `skip_frames+1`
        /// frames with `sim_dt` scaled by the stride (bake speedup).
        #[serde(default)]
        skip_frames: usize,
    },
    /// K-SIM16 Repeat Zone: stateless loop feeding `state_param`.
    RepeatZone {
        initial: String,
        body_nodes: BTreeMap<String, GeoNodeKind>,
        state_param: String,
        body_output: String,
        iterations: usize,
    },
    /// K-SIM16 For Each Geometry Element: body subgraph evaluated per
    /// element (point = single-vertex mesh, face = single-face mesh),
    /// outputs joined (Blender per-element semantics subset).
    ForEachElement {
        input: String,
        domain: String,
        body_nodes: BTreeMap<String, GeoNodeKind>,
        body_output: String,
    },
    /// Deterministic snapshot marker storing `bake_hash` on mesh output (§1C).
    BakeGeometry {
        input: String,
        bake_id: String,
    },
    /// Reads a Wavefront OBJ file into `GeoValue::Mesh` (§1C).
    ImportObj {
        path: String,
    },
    /// Reads a binary or ASCII STL file into `GeoValue::Mesh` (§1C).
    ImportStl {
        path: String,
    },
    /// Reads XYZ rows from CSV into `GeoValue::Points` (§1C).
    ImportCsv {
        path: String,
    },
    /// Reads plain-text file stats (`line_count`, `byte_count`) into `Bundle` (§1C).
    ImportText {
        path: String,
    },
    /// Reads an ASCII PLY file into `GeoValue::Mesh` or `GeoValue::Points` (§1C).
    ImportPly {
        path: String,
    },
    /// Reads a sparse-volume file into `GeoValue::SparseVolume`: either the
    /// Aetheria-custom container written by `ExportVdb`, or a real OpenVDB
    /// `.vdb` archive (FloatGrid subset: modern file versions, LZ4/ZLIB
    /// Blosc or ZIP payloads, uniform voxel scale; see `nodes::openvdb`).
    /// Unsupported variants are rejected with an explicit error.
    /// The variant name is kept for serialized-graph compatibility.
    ImportVdb {
        path: String,
    },
    /// Reads a Niantic `.spz` Gaussian splat cloud (gzip or raw `NGSP` v2/v3/v4 -> `GeoValue::Points`).
    ImportSpz {
        path: String,
    },
    /// Converts a dense `VolumeGrid` into an `8x8x8`-bricked `SparseVolumeGrid`.
    ToSparseVolume {
        volume: String,
        #[serde(default = "default_sparse_tol")]
        tolerance: f32,
    },
    /// Materializes a `SparseVolumeGrid` into a dense `VolumeGrid`.
    ToDenseVolume {
        volume: String,
    },
    /// Iterative XPBD distance-constraint solver for cloth/softbody meshes.
    XpbdSolver {
        mesh: String,
        #[serde(default = "default_xpbd_steps")]
        steps: usize,
        #[serde(default = "default_xpbd_dt")]
        dt: f64,
        #[serde(default = "default_gravity_z")]
        gravity: [f64; 3],
        #[serde(default = "default_one_f64")]
        stiffness: f64,
        #[serde(default = "default_damping")]
        damping: f64,
        #[serde(default)]
        pin_top: bool,
        #[serde(default)]
        floor_z: Option<f64>,
        /// K-SIM16: Gauss-Seidel passes per step (default 4).
        #[serde(default = "default_xpbd_iters")]
        iterations: usize,
        /// K-SIM16 pin_position constraint: vertex indices held fixed.
        #[serde(default)]
        pinned_indices: Vec<usize>,
        /// K-SIM16 rod_bend_twist analogue: diagonal (bend) distance
        /// constraints across face diagonals; 0 disables (legacy).
        #[serde(default)]
        bend_stiffness: f64,
        /// K-SIM16 friction_edge/face analogue: tangential velocity
        /// damping for verts resting on `floor_z` (0..1).
        #[serde(default)]
        friction: f64,
        /// K-SIM16 constraint graph coloring: order distance
        /// constraints by greedy edge coloring (parallel-safe groups).
        #[serde(default)]
        constraint_coloring: bool,
        /// Optional mesh obstacle collider node pushed out with normal projection and friction.
        #[serde(default)]
        collider: Option<String>,
    },
    // --- K-SIM18 spatial / stats / instances / mesh / curves ---
    GeometryProximity {
        mesh: String,
        target: String,
    },
    Raycast {
        mesh: String,
        origin: [f64; 3],
        direction: [f64; 3],
        #[serde(default = "default_raycast_max")]
        max_distance: f64,
    },
    IndexOfNearest {
        mesh: String,
        points: String,
    },
    SampleNearestSurface {
        mesh: String,
        position: [f64; 3],
    },
    SampleUvSurface {
        mesh: String,
        uv: [f64; 2],
    },
    AccumulateField {
        mesh: String,
        field: Box<FieldExpr>,
    },
    AttributeStatistic {
        mesh: String,
        attribute: String,
        statistic: String,
    },
    FieldVariance {
        mesh: String,
        field: Box<FieldExpr>,
    },
    CaptureAttribute {
        mesh: String,
        field: Box<FieldExpr>,
        #[serde(default = "default_point_domain")]
        domain: String,
        name: String,
    },
    DomainSize {
        mesh: String,
        domain: String,
    },
    GetAttributeNames {
        mesh: String,
    },
    SortElements {
        mesh: String,
        field: Box<FieldExpr>,
        #[serde(default)]
        descending: bool,
    },
    SplitToInstances {
        mesh: String,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    InstancesToPoints {
        instances: String,
    },
    SetInstanceTransform {
        instances: String,
        #[serde(default)]
        translate: [f64; 3],
        #[serde(default)]
        rotate_yaw_deg: f64,
        #[serde(default = "default_unit_scale")]
        scale: [f64; 3],
    },
    /// Translates each instance position (Blender Translate Instances).
    TranslateInstances {
        instances: String,
        #[serde(default)]
        translation: [f64; 3],
        #[serde(default = "default_true_bool")]
        local_space: bool,
    },
    /// Rotates instances around Z (or world/local axes; Blender Rotate Instances).
    RotateInstances {
        instances: String,
        #[serde(default)]
        rotation_deg: [f64; 3],
        #[serde(default = "default_true_bool")]
        local_space: bool,
    },
    /// Scales instances around `center` or local origin (Blender Scale Instances).
    ScaleInstances {
        instances: String,
        #[serde(default = "default_unit_scale")]
        scale: [f64; 3],
        #[serde(default)]
        center: [f64; 3],
        #[serde(default = "default_true_bool")]
        local_space: bool,
    },
    BoundingBox {
        mesh: String,
    },
    ConvexHull {
        mesh: String,
    },
    /// Delaunay triangulation of the input points' XY projection
    /// (Blender Delaunay Triangulation node; mesh output subset,
    /// no constrained inputs or Triangle Indices field output).
    Delaunay2D {
        mesh: String,
    },
    Triangulate {
        mesh: String,
    },
    MergeByDistance {
        mesh: String,
        #[serde(default)]
        distance: f64,
    },
    /// Merges points within a distance (Blender Merge Points; audit F40).
    MergePoints {
        input: String,
        #[serde(default = "default_merge_points_distance")]
        distance: f64,
    },
    /// Sets geometry to point cloud type (Blender Set Point Cloud Type;
    /// audit F40). Optional selection field keeps matching points.
    SetPointCloudType {
        input: String,
        #[serde(default)]
        selection: Option<Box<FieldExpr>>,
    },
    /// Curves along face-group boundaries (Blender Face Group Boundaries;
    /// audit F40). Boundary edges emit as curve point pairs.
    FaceGroupBoundaries {
        mesh: String,
    },
    /// Sets geometry name attribute (Blender Set Geometry Name; audit F40).
    SetGeometryName {
        geometry: String,
        name: String,
    },
    /// Returns material list from geometry (Blender Geometry Materials; audit F40).
    GeometryMaterials {
        geometry: String,
    },
    ScaleElements {
        mesh: String,
        #[serde(default = "default_one_f64")]
        scale: f64,
    },
    FlipFaces {
        mesh: String,
    },
    SeparateGeometry {
        mesh: String,
        selection_field: Box<FieldExpr>,
    },
    DuplicateElements {
        mesh: String,
        #[serde(default = "default_one_usize")]
        copies: usize,
        #[serde(default)]
        offset: [f64; 3],
    },
    ClusterByConnected {
        mesh: String,
    },
    ClusterByDistance {
        mesh: String,
        distance: f64,
    },
    ShortestEdgePaths {
        mesh: String,
        sources: Vec<usize>,
    },
    ConstructCurves {
        points: String,
    },
    SampleCurve {
        curve: String,
        #[serde(default)]
        factor: f64,
    },
    CurveLength {
        curve: String,
    },
    SetCurveRadius {
        curve: String,
        field: Box<FieldExpr>,
    },
    /// Sets the point-domain `tilt` attribute from a field (Blender
    /// Set Curve Tilt).
    SetCurveTilt {
        curve: String,
        tilt_field: Box<FieldExpr>,
    },
    /// Sets the point-domain `radius` attribute (Blender Set Point Radius;
    /// same storage/eval as Set Curve Radius in this graph model).
    SetPointRadius {
        curve: String,
        radius_field: Box<FieldExpr>,
    },
    /// Sets the spline NURBS order attribute `nurbs_order` from a field
    /// (Blender Set NURBS Order; spline-domain field, evaluated once).
    SetNurbsOrder {
        curve: String,
        order_field: Box<FieldExpr>,
    },
    /// Sets per-point NURBS weights attribute `nurbs_weight` from a field
    /// (Blender Set NURBS Weight).
    SetNurbsWeight {
        curve: String,
        weight_field: Box<FieldExpr>,
    },
    /// Sets the spline cyclic flag attribute `cyclic` from a bool
    /// field evaluated once per spline (Blender Set Spline Cyclic;
    /// stored, not yet consumed by curve evaluation).
    SetSplineCyclic {
        curve: String,
        #[serde(default = "default_cyclic_field")]
        cyclic: Box<FieldExpr>,
    },
    /// Sets the spline resolution attribute `resolution` from an
    /// int field evaluated once per spline (Blender Set Spline
    /// Resolution; stored, evaluation uses its own resolution).
    SetSplineResolution {
        curve: String,
        #[serde(default = "default_spline_resolution")]
        resolution: Box<FieldExpr>,
    },
    /// Scene time in seconds (Blender Scene Time node; reads the graph
    /// evaluation scene-time scope, default 0 outside a timed scope).
    InputSceneTime {},
    OffsetPointInCurve {
        curve: String,
        #[serde(default)]
        offset: i64,
    },
    MaterialReplace {
        mesh: String,
        from_index: i64,
        to_index: i64,
    },
    // --- K-SIM19 function nodes (matrix / string / list / bundle) ---
    CombineMatrix {
        #[serde(default)]
        translate: [f64; 3],
        #[serde(default)]
        rotate_deg: [f64; 3],
        #[serde(default = "default_unit_scale")]
        scale: [f64; 3],
    },
    MatrixMultiply {
        a: String,
        b: String,
    },
    MatrixInvert {
        input: String,
    },
    MatrixTranspose {
        input: String,
    },
    MatrixDeterminant {
        input: String,
    },
    MatrixTransformPoint {
        matrix: String,
        point: [f64; 3],
    },
    MatrixProjectPoint {
        matrix: String,
        point: [f64; 3],
    },
    InputString {
        value: String,
    },
    StringLength {
        input: String,
    },
    StringFind {
        input: String,
        pattern: String,
    },
    StringFormat {
        template: String,
        value_input: String,
    },
    StringMatch {
        input: String,
        pattern: String,
    },
    StringReplace {
        input: String,
        from: String,
        to: String,
    },
    StringReverse {
        input: String,
    },
    StringSetCase {
        input: String,
        mode: String,
    },
    StringSlice {
        input: String,
        start: i64,
        end: i64,
    },
    StringSplit {
        input: String,
        #[serde(default)]
        delimiter: String,
    },
    /// Joins a list of strings (or a scalar string) with `delimiter`
    /// (Blender `StringJoin`; inverse of `StringSplit`).
    StringJoin {
        input: String,
        #[serde(default)]
        delimiter: String,
    },
    StringToValue {
        input: String,
    },
    ValueToString {
        input: String,
    },
    SpecialCharacters {
        char_kind: String,
    },
    StringToCurves {
        input: String,
        #[serde(default = "default_one_f64")]
        size: f64,
        #[serde(default)]
        align_x: String,
        #[serde(default = "default_one_f64")]
        character_spacing: f64,
        #[serde(default = "default_one_f64")]
        word_spacing: f64,
        #[serde(default = "default_one_f64")]
        line_spacing: f64,
    },
    ListLength {
        input: String,
    },
    SortList {
        input: String,
        #[serde(default)]
        descending: bool,
    },
    FilterList {
        input: String,
    },
    FieldToList {
        mesh: String,
        field: Box<FieldExpr>,
    },
    GetBundleItem {
        bundle: String,
        item: String,
    },
    StoreBundleItem {
        bundle: String,
        item: String,
        value_input: String,
    },
    ClosureToList {
        input: String,
    },
    // --- K-SIM15 control flow / context / nested groups ---
    /// Blender Menu Switch: selects `inputs[menu_index]`.
    MenuSwitch {
        inputs: Vec<String>,
        menu_index: usize,
    },
    /// Blender Index Switch: selects `inputs[index]`.
    IndexSwitch {
        inputs: Vec<String>,
        index: i64,
    },
    /// Viewer passthrough (preview via `evaluate_viewer`).
    Viewer {
        input: String,
    },
    /// Warning passthrough (message collected via `collect_warnings`).
    Warning {
        input: String,
        message: String,
    },
    /// Scene context: passthrough of another object supplied as an
    /// external input under `object_key` (Blender Object Info analogue).
    ObjectInfo {
        object_key: String,
    },
    /// Scene context: the host object itself (external `"input"` mesh).
    SelfObject {
        #[serde(default = "default_self_object_input")]
        input: String,
    },
    /// Nested node group: evaluates the inline subgraph with its
    /// `"input"` external bound to this node's evaluated input mesh.
    NodeGroup {
        subgraph: Box<GeometryNodeGraph>,
        input: String,
    },
    /// Points primitive (Blender `node_geo_points.cc`): generates `count`
    /// points with evaluated `position_field` (default origin) and
    /// `radius_field` (default 0.1).
    Points {
        count: usize,
        #[serde(default)]
        position_field: Option<Box<VectorFieldExpr>>,
        #[serde(default)]
        radius_field: Option<Box<FieldExpr>>,
    },
    /// Set Mesh Normal (Blender `node_geo_set_mesh_normal.cc`): writes
    /// normalized custom normals on `"point"`, `"face"`, or `"corner"` domain
    /// into the `custom_normal` attribute (honored by subsequent field sites).
    SetMeshNormal {
        input: String,
        normal_field: Box<VectorFieldExpr>,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
        #[serde(default = "default_corner_domain")]
        domain: String,
    },
    /// Store Named Vector Attribute (Float3) across Point/Edge/Face/FaceCorner.
    StoreNamedVectorAttribute {
        input: String,
        name: String,
        domain: String,
        value_field: Box<VectorFieldExpr>,
    },
    /// Store Named Color Attribute (RGBA) across Point/Edge/Face/FaceCorner.
    StoreNamedColorAttribute {
        input: String,
        name: String,
        domain: String,
        value_field: Box<ColorFieldExpr>,
    },
    /// Edge Vertices multi-output bundle (`vertex_index_1`, `vertex_index_2`,
    /// `edge_length`, `edge_count`).
    EdgeVertices {
        mesh: String,
    },
}

fn default_corner_domain() -> String {
    "corner".to_string()
}

fn default_self_object_input() -> String {
    "input".to_string()
}

fn default_sparse_tol() -> f32 {
    1e-6
}
fn default_raycast_max() -> f64 {
    1e9
}
fn default_xpbd_steps() -> usize {
    12
}
fn default_xpbd_iters() -> usize {
    4
}
fn default_one_f32() -> f32 {
    1.0
}
fn default_xpbd_dt() -> f64 {
    1.0 / 60.0
}
fn default_gravity_z() -> [f64; 3] {
    [0.0, 0.0, -9.81]
}
fn default_damping() -> f64 {
    0.02
}

fn default_poisson_iters() -> usize {
    16
}

fn default_one_usize() -> usize {
    1
}
fn default_two_usize() -> usize {
    2
}
fn default_line_count() -> usize {
    2
}
fn default_merge_points_distance() -> f64 {
    0.01
}
fn default_fill_ngon() -> MeshCircleFillType {
    MeshCircleFillType::Ngon
}
fn default_subdivide_mesh_level() -> u8 {
    1
}
fn default_hair_guides() -> usize {
    16
}
fn default_hair_points() -> usize {
    5
}
fn default_hair_len() -> f64 {
    0.25
}
fn default_hair_root_r() -> f64 {
    0.006
}
fn default_hair_tip_r() -> f64 {
    0.001
}
fn default_hair_radial() -> usize {
    6
}

fn default_bevel_segments() -> usize {
    1
}

fn default_bevel_profile() -> f64 {
    2.0
}

fn default_edge_split_angle() -> f64 {
    30.0
}

fn default_uv_unwrap_angle() -> f64 {
    66.0
}

fn default_uv_margin() -> f32 {
    0.001
}

fn default_image_depth() -> u32 {
    4
}

fn default_count_field() -> Box<FieldExpr> {
    Box::new(FieldExpr::Const { value: 1.0 })
}

fn default_cyclic_field() -> Box<FieldExpr> {
    Box::new(FieldExpr::Const { value: 0.0 })
}

fn default_spline_resolution() -> Box<FieldExpr> {
    Box::new(FieldExpr::Const { value: 12.0 })
}

fn default_unit_scale() -> [f64; 3] {
    [1.0, 1.0, 1.0]
}
fn default_radial_segs() -> usize {
    10
}
fn default_sdf_padding() -> f64 {
    0.5
}
fn default_true_bool() -> bool {
    true
}
fn default_rough() -> f32 {
    0.55
}
fn default_point_domain() -> String {
    "point".to_string()
}
fn default_color_mode_rgb() -> String {
    "rgb".to_string()
}
fn default_handle_mode_both() -> String {
    "both".to_string()
}
fn default_gp_color_mode_stroke() -> String {
    "stroke".to_string()
}

/// Directed Acyclic Graph of Geometry Nodes evaluated deterministically into a [`PolyMesh`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeometryNodeGraph {
    pub nodes: BTreeMap<String, GeoNodeKind>,
    pub output_node: String,
}

pub(super) fn rotate_euler_xyz(v: Vec3, deg: [f64; 3]) -> Vec3 {
    let rx = deg[0].to_radians();
    let ry = deg[1].to_radians();
    let rz = deg[2].to_radians();
    let (sx, cx) = rx.sin_cos();
    let p1 = Vec3::new(v.x, v.y * cx - v.z * sx, v.y * sx + v.z * cx);
    let (sy, cy) = ry.sin_cos();
    let p2 = Vec3::new(p1.x * cy + p1.z * sy, p1.y, -p1.x * sy + p1.z * cy);
    let (sz, cz) = rz.sin_cos();
    Vec3::new(p2.x * cz - p2.y * sz, p2.x * sz + p2.y * cz, p2.z)
}

fn rotate_align_z_to(v: Vec3, n: Vec3) -> Vec3 {
    let dir = if n.len() > 1e-8 { n.normalized() } else { Vec3::Z };
    let z = Vec3::Z;
    let d = z.dot(dir).clamp(-1.0, 1.0);
    if d > 0.9999 {
        return v;
    }
    if d < -0.9999 {
        return Vec3::new(v.x, -v.y, -v.z);
    }
    let axis = z.cross(dir).normalized();
    let angle = d.acos();
    let (sa, ca) = angle.sin_cos();
    v * ca + axis.cross(v) * sa + axis * axis.dot(v) * (1.0 - ca)
}

pub(super) fn transform_mesh(mesh: &PolyMesh, translate: Vec3, rotate_deg: [f64; 3], scale: Vec3) -> PolyMesh {
    let mut out = mesh.clone();
    for v in &mut out.verts {
        let s = Vec3::new(v.x * scale.x, v.y * scale.y, v.z * scale.z);
        let r = rotate_euler_xyz(s, rotate_deg);
        *v = r + translate;
    }
    if scale.x * scale.y * scale.z < 0.0 {
        for f in &mut out.faces {
            f.verts.reverse();
            if !f.uvs.is_empty() {
                f.uvs.reverse();
            }
        }
    }
    out
}

pub(super) fn append_mesh(dst: &mut PolyMesh, src: &PolyMesh, _op_id: u32) {
    dst.append_mesh(src);
}

pub(crate) fn distribute_points_on_mesh(
    mesh: &PolyMesh,
    count: usize,
    seed: u64,
    density_field: Option<&FieldExpr>,
) -> Vec<PointSample> {
    if count == 0 || mesh.faces.is_empty() || mesh.verts.is_empty() {
        return Vec::new();
    }
    let mut tris: Vec<([Vec3; 3], Vec3, f64)> = Vec::new();
    let mut total_weight = 0.0f64;
    for face in &mesh.faces {
        if face.verts.len() < 3 {
            continue;
        }
        let v0 = mesh.verts[face.verts[0]];
        for k in 1..(face.verts.len() - 1) {
            let v1 = mesh.verts[face.verts[k]];
            let v2 = mesh.verts[face.verts[k + 1]];
            let c = (v1 - v0).cross(v2 - v0);
            let area = c.len() * 0.5;
            if area > 1e-10 && area.is_finite() {
                let n = c.normalized();
                let center = (v0 + v1 + v2) / 3.0;
                let w_mul = density_field
                    .map(|fe| {
                        fe.eval(&FieldContext {
                            index: tris.len(),
                            count: mesh.faces.len().max(1),
                            pos: center,
                            normal: n,
                            seed,
                        ..Default::default() })
                        .max(0.0)
                    })
                    .unwrap_or(1.0);
                let w = area * w_mul;
                if w > 1e-12 {
                    total_weight += w;
                    tris.push(([v0, v1, v2], n, total_weight));
                }
            }
        }
    }
    if tris.is_empty() || total_weight <= 1e-12 {
        return Vec::new();
    }
    let mut pts = Vec::with_capacity(count);
    for i in 0..count {
        let pick = hash_unit_f64(seed, i, 1) * total_weight;
        let idx = tris
            .partition_point(|t| t.2 < pick)
            .min(tris.len().saturating_sub(1));
        let (tv, n, _) = tris[idx];
        let r1 = hash_unit_f64(seed, i, 2).sqrt();
        let r2 = hash_unit_f64(seed, i, 3);
        let pos = tv[0] * (1.0 - r1) + tv[1] * (r1 * (1.0 - r2)) + tv[2] * (r1 * r2);
        let yaw_rad = hash_unit_f64(seed, i, 4) * std::f64::consts::TAU;
        pts.push(PointSample { pos, normal: n, yaw_rad });
    }
    pts
}

pub(crate) fn icosphere_mesh(radius: f64, subdivisions: usize) -> PolyMesh {
    let t = (1.0 + 5.0f64.sqrt()) * 0.5;
    let mut verts: Vec<Vec3> = [
        (-1.0, t, 0.0),
        (1.0, t, 0.0),
        (-1.0, -t, 0.0),
        (1.0, -t, 0.0),
        (0.0, -1.0, t),
        (0.0, 1.0, t),
        (0.0, -1.0, -t),
        (0.0, 1.0, -t),
        (t, 0.0, -1.0),
        (t, 0.0, 1.0),
        (-t, 0.0, -1.0),
        (-t, 0.0, 1.0),
    ]
    .iter()
    .map(|&(x, y, z)| Vec3::new(x, y, z).normalized() * radius)
    .collect();
    let mut faces: Vec<[usize; 3]> = vec![
        [0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11],
        [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8],
        [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9],
        [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1],
    ];
    for _ in 0..subdivisions.min(5) {
        let mut cache: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        let mut midpoint = |a: usize, b: usize, verts: &mut Vec<Vec3>| -> usize {
            let key = if a < b { (a, b) } else { (b, a) };
            if let Some(&idx) = cache.get(&key) {
                return idx;
            }
            let mid = ((verts[a] + verts[b]) * 0.5).normalized() * radius;
            verts.push(mid);
            let idx = verts.len() - 1;
            cache.insert(key, idx);
            idx
        };
        let mut next_faces: Vec<[usize; 3]> = Vec::with_capacity(faces.len() * 4);
        for [a, b, c] in faces.iter().copied() {
            let ab = midpoint(a, b, &mut verts);
            let bc = midpoint(b, c, &mut verts);
            let ca = midpoint(c, a, &mut verts);
            next_faces.push([a, ab, ca]);
            next_faces.push([b, bc, ab]);
            next_faces.push([c, ca, bc]);
            next_faces.push([ab, bc, ca]);
        }
        faces = next_faces;
    }
    let mut mesh = PolyMesh::new();
    mesh.verts = verts;
    for [a, b, c] in faces {
        mesh.faces.push(crate::core::mesh::Face {
            verts: smallvec![a, b, c],
            lineage: crate::core::mesh::LineageId::default(),
            tags: Default::default(),
            op_id: 1,
            mat_id: 0,
            uvs: Vec::new(),
            colors: Vec::new(),
            corner_normals: Vec::new(),
            surface: None,
            face_set: 0,
        });
    }
    mesh
}

pub(super) fn ray_triangle_hit(origin: Vec3, dir: Vec3, a: Vec3, b: Vec3, c: Vec3) -> bool {
    // Möller–Trumbore, front/back faces both count for parity tests.
    let e1 = b - a;
    let e2 = c - a;
    let h = dir.cross(e2);
    let det = e1.dot(h);
    if det.abs() < 1e-12 {
        return false;
    }
    let inv = 1.0 / det;
    let s = origin - a;
    let u = s.dot(h) * inv;
    if !(0.0..=1.0).contains(&u) {
        return false;
    }
    let q = s.cross(e1);
    let v = dir.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return false;
    }
    let t = e2.dot(q) * inv;
    t > 1e-9
}

pub(super) fn point_in_mesh(mesh: &PolyMesh, p: Vec3) -> bool {
    let mut crossings = 0usize;
    for face in &mesh.faces {
        if face.verts.len() < 3 {
            continue;
        }
        let a = mesh.verts[face.verts[0]];
        for i in 1..face.verts.len() - 1 {
            let b = mesh.verts[face.verts[i]];
            let c = mesh.verts[face.verts[i + 1]];
            if ray_triangle_hit(p, Vec3::X, a, b, c) {
                crossings += 1;
            }
        }
    }
    crossings % 2 == 1
}

pub(super) fn mesh_bounds(mesh: &PolyMesh) -> Option<(Vec3, Vec3)> {
    let first = mesh.verts.first()?;
    let mut min = *first;
    let mut max = *first;
    for v in &mesh.verts {
        min.x = min.x.min(v.x);
        min.y = min.y.min(v.y);
        min.z = min.z.min(v.z);
        max.x = max.x.max(v.x);
        max.y = max.y.max(v.y);
        max.z = max.z.max(v.z);
    }
    Some((min, max))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FieldReduction {
    Average,
    Min,
    Max,
}

pub(super) fn reduce_field_over_mesh(
    graph: &GeometryNodeGraph,
    input: &str,
    field: &FieldExpr,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
    reduction: FieldReduction,
) -> Result<f64, String> {
    let mesh = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(input, external, visiting, cache)?)?;
    if mesh.verts.is_empty() {
        return Err("[CHECK] Field reduction needs a non-empty mesh".into());
    }
    let normals = vertex_normals(&mesh);
    let islands = compute_island_ids(&mesh);
    let neighbors = compute_neighbor_info(&mesh);
    let topology = std::sync::Arc::new(MeshTopology::from_mesh(&mesh));
    let mut acc = match reduction {
        FieldReduction::Min => f64::INFINITY,
        FieldReduction::Max => f64::NEG_INFINITY,
        FieldReduction::Average => 0.0,
    };
    for (i, pos) in mesh.verts.iter().enumerate() {
        let v = field.eval(&FieldContext {
            index: i,
            count: mesh.verts.len(),
            pos: *pos,
            normal: normals[i],
            seed: 0,
            id: i as i64,
            island_id: islands[i] as i64,
            neighbor_count: neighbors.vert_counts[i] as f64,
            is_boundary: neighbors.vert_boundary[i],
            topology: Some(topology.clone()),
            ..Default::default()
        });
        acc = match reduction {
            FieldReduction::Average => acc + v,
            FieldReduction::Min => acc.min(v),
            FieldReduction::Max => acc.max(v),
        };
    }
    Ok(match reduction {
        FieldReduction::Average => acc / mesh.verts.len() as f64,
        _ => acc,
    })
}


/// K-SIM16 constraint graph coloring: greedy edge coloring of the
/// mesh distance-constraint graph (edges sorted lexicographically).
/// Returns one color per edge; edges sharing a vertex always differ,
/// so same-color constraints are independent (parallel-safe groups).
pub fn color_distance_constraints(mesh: &PolyMesh) -> Vec<usize> {
    let mut edge_set = BTreeSet::new();
    for f in &mesh.faces {
        let k = f.verts.len();
        for i in 0..k {
            let a = f.verts[i];
            let b = f.verts[(i + 1) % k];
            if a != b {
                edge_set.insert((a.min(b), a.max(b)));
            }
        }
    }
    let edges: Vec<(usize, usize)> = edge_set.into_iter().collect();
    let mut colors = vec![0usize; edges.len()];
    let mut vert_colors: std::collections::HashMap<usize, std::collections::HashSet<usize>> =
        std::collections::HashMap::new();
    for (ei, &(a, b)) in edges.iter().enumerate() {
        let mut used: std::collections::HashSet<usize> = std::collections::HashSet::new();
        if let Some(s) = vert_colors.get(&a) {
            used.extend(s.iter().copied());
        }
        if let Some(s) = vert_colors.get(&b) {
            used.extend(s.iter().copied());
        }
        let mut c = 0usize;
        while used.contains(&c) {
            c += 1;
        }
        colors[ei] = c;
        vert_colors.entry(a).or_default().insert(c);
        vert_colors.entry(b).or_default().insert(c);
    }
    colors
}

thread_local! {
    static NODE_GROUP_DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn eval_node_group(
    subgraph: &GeometryNodeGraph,
    input: &str,
    parent: &GeometryNodeGraph,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let depth = NODE_GROUP_DEPTH.with(|c| {
        let d = c.get() + 1;
        c.set(d);
        d
    });
    if depth > 16 {
        NODE_GROUP_DEPTH.with(|c| c.set(depth - 1));
        return Err("[CHECK] NodeGroup nesting exceeds 16 levels".into());
    }
    let result = (|| -> Result<GeoValue, String> {
        let val = parent.eval_node(input, external, visiting, cache)?;
        let mesh = GeometryNodeGraph::coerce_to_mesh(val)?;
        let mut ext = external.clone();
        ext.insert("input".to_string(), mesh);
        let mut visiting2 = BTreeSet::new();
        let mut cache2 = BTreeMap::new();
        subgraph.eval_node(&subgraph.output_node.clone(), &ext, &mut visiting2, &mut cache2)
    })();
    NODE_GROUP_DEPTH.with(|c| c.set(depth - 1));
    result
}

thread_local! {
    static EXTERNAL_GP_INPUTS: std::cell::RefCell<BTreeMap<String, GeoGreasePencil>> =
        const { std::cell::RefCell::new(BTreeMap::new()) };
}

pub(super) fn current_external_gp(key: &str) -> Option<GeoGreasePencil> {
    EXTERNAL_GP_INPUTS.with(|cell| cell.borrow().get(key).cloned())
}

struct ExternalGpScopeGuard {
    prev_gp: BTreeMap<String, GeoGreasePencil>,
    prev_time: f64,
}

impl Drop for ExternalGpScopeGuard {
    fn drop(&mut self) {
        EXTERNAL_GP_INPUTS.with(|cell| {
            *cell.borrow_mut() = std::mem::take(&mut self.prev_gp);
        });
        super::field::set_scene_time_scope(self.prev_time);
    }
}

impl GeometryNodeGraph {
    /// Evaluates the DAG with an injected Grease Pencil input map and scene time,
    /// returning the final [`GeoGreasePencil`] component.
    pub fn evaluate_gp_with_inputs(
        &self,
        external_meshes: &BTreeMap<String, PolyMesh>,
        external_gp: &BTreeMap<String, GeoGreasePencil>,
        scene_time_s: f64,
    ) -> Result<GeoGreasePencil, String> {
        let prev_gp = EXTERNAL_GP_INPUTS.with(|cell| {
            std::mem::replace(&mut *cell.borrow_mut(), external_gp.clone())
        });
        let prev_time = super::field::set_scene_time_scope(scene_time_s);
        let _guard = ExternalGpScopeGuard { prev_gp, prev_time };
        let mut cache: BTreeMap<String, GeoValue> = BTreeMap::new();
        let mut visiting: BTreeSet<String> = BTreeSet::new();
        self.eval_grease_pencil(&self.output_node, external_meshes, &mut visiting, &mut cache)
    }

    /// Evaluates the DAG bottom-up starting at `output_node`, rejecting cycles with `[CHECK]`.
    pub fn evaluate_mesh(
        &self,
        external_inputs: &BTreeMap<String, PolyMesh>,
    ) -> Result<PolyMesh, String> {
        let mut cache: BTreeMap<String, GeoValue> = BTreeMap::new();
        let mut visiting: BTreeSet<String> = BTreeSet::new();
        let val = self.eval_node(&self.output_node, external_inputs, &mut visiting, &mut cache)?;
        Self::coerce_to_mesh(val)
    }

    /// Like [`Self::evaluate_mesh`] with a scene-time scope for
    /// `FieldExpr::SceneTime` (K-SIM15 scene context).
    pub fn evaluate_mesh_with_time(
        &self,
        external_inputs: &BTreeMap<String, PolyMesh>,
        scene_time_s: f64,
    ) -> Result<PolyMesh, String> {
        let prev = super::field::set_scene_time_scope(scene_time_s);
        let r = self.evaluate_mesh(external_inputs);
        super::field::set_scene_time_scope(prev);
        r
    }

    /// Evaluates a single named node (Viewer preview, K-SIM15).
    pub fn evaluate_viewer(
        &self,
        node_id: &str,
        external_inputs: &BTreeMap<String, PolyMesh>,
    ) -> Result<GeoValue, String> {
        let mut cache: BTreeMap<String, GeoValue> = BTreeMap::new();
        let mut visiting: BTreeSet<String> = BTreeSet::new();
        self.eval_node(node_id, external_inputs, &mut visiting, &mut cache)
    }

    /// Collects `Warning` node messages (including inside nested groups).
    pub fn collect_warnings(&self) -> Vec<String> {
        let mut out = Vec::new();
        for kind in self.nodes.values() {
            match kind {
                GeoNodeKind::Warning { message, .. } => out.push(message.clone()),
                GeoNodeKind::NodeGroup { subgraph, .. } => {
                    out.extend(subgraph.collect_warnings())
                }
                _ => {}
            }
        }
        out
    }

    pub(super) fn coerce_to_mesh(val: GeoValue) -> Result<PolyMesh, String> {
        match val {
            GeoValue::Mesh(m) => Ok(m),
            GeoValue::Attributed { mut mesh, attributes } => {
                mesh.named_attributes.merge_from(&attributes);
                Ok(mesh)
            }
            GeoValue::Instances(list) => {
                let mut combined = PolyMesh::new();
                for (idx, inst) in list.iter().enumerate() {
                    let mut m = inst.mesh.clone();
                    m.verts = inst
                        .mesh
                        .verts
                        .iter()
                        .map(|&v| {
                            let s = Vec3::new(
                                v.x * inst.scale.x,
                                v.y * inst.scale.y,
                                v.z * inst.scale.z,
                            );
                            let r3 = if inst.rot_deg[0].abs() > 1e-12
                                || inst.rot_deg[1].abs() > 1e-12
                                || inst.rot_deg[2].abs() > 1e-12
                            {
                                rotate_euler_xyz(s, inst.rot_deg)
                            } else {
                                s
                            };
                            let (sy, cy) = inst.yaw_rad.sin_cos();
                            let rz = Vec3::new(r3.x * cy - r3.y * sy, r3.x * sy + r3.y * cy, r3.z);
                            rotate_align_z_to(rz, inst.normal) + inst.pos
                        })
                        .collect();
                    if inst.scale.x * inst.scale.y * inst.scale.z < 0.0 {
                        for f in &mut m.faces {
                            f.verts.reverse();
                        }
                    }
                    append_mesh(&mut combined, &m, (idx as u32) + 1);
                }
                Ok(combined)
            }
            other => Err(format!(
                "[CHECK] GeometryNodeGraph output expected Mesh/Instances, got {:?}",
                std::mem::discriminant(&other)
            )),
        }
    }

    /// Extracts polyline points from `Curve` or `AttributedCurve` values.
    /// Attributed Bezier curves are sampled through their resolved handles
    /// (kernel parity §7); Poly/Nurbs curves pass their points through.
    pub(super) fn curve_points_of(val: GeoValue) -> Result<Vec<Vec3>, String> {
        match val {
            GeoValue::Curve(pts) => Ok(pts),
            GeoValue::AttributedCurve {
                points,
                handles_left,
                handles_right,
                spline_type,
                attributes,
            } => Ok(sample_attributed_curve(
                &points,
                &handles_left,
                &handles_right,
                spline_type,
                &attributes,
            )),
            other => Err(format!(
                "[CHECK] expected Curve input, got {:?}",
                std::mem::discriminant(&other)
            )),
        }
    }

    /// Evaluates a curve input into attributed form: plain curves gain
    /// point handles, `Poly` type, and empty attributes (parity G33).
    pub(super) fn eval_curve_attributed(
        &self,
        input: &str,
        external: &BTreeMap<String, PolyMesh>,
        visiting: &mut BTreeSet<String>,
        cache: &mut BTreeMap<String, GeoValue>,
    ) -> Result<(Vec<Vec3>, Vec<Vec3>, Vec<Vec3>, CurveSplineType, GeometryAttributes), String>
    {
        match self.eval_node(input, external, visiting, cache)? {
            GeoValue::AttributedCurve {
                points,
                handles_left,
                handles_right,
                spline_type,
                attributes,
            } => Ok((points, handles_left, handles_right, spline_type, attributes)),
            GeoValue::Curve(points) => {
                let handles = points.clone();
                Ok((
                    points,
                    handles.clone(),
                    handles,
                    CurveSplineType::Poly,
                    GeometryAttributes::new(),
                ))
            }
            other => Err(format!(
                "[CHECK] expected Curve input, got {:?}",
                std::mem::discriminant(&other)
            )),
        }
    }

    pub(super) fn eval_grease_pencil(
        &self,
        input: &str,
        external: &BTreeMap<String, PolyMesh>,
        visiting: &mut BTreeSet<String>,
        cache: &mut BTreeMap<String, GeoValue>,
    ) -> Result<GeoGreasePencil, String> {
        match self.eval_node(input, external, visiting, cache)? {
            GeoValue::GreasePencil(mut gp) => {
                for stroke in &mut gp.strokes {
                    stroke.normalize_lengths();
                }
                Ok(gp)
            }
            other => Err(format!(
                "[CHECK] expected Grease Pencil input, got {:?}",
                std::mem::discriminant(&other)
            )),
        }
    }

    pub(super) fn eval_mesh_attributed(
        &self,
        input: &str,
        external: &BTreeMap<String, PolyMesh>,
        visiting: &mut BTreeSet<String>,
        cache: &mut BTreeMap<String, GeoValue>,
    ) -> Result<(PolyMesh, GeometryAttributes), String> {
        match self.eval_node(input, external, visiting, cache)? {
            GeoValue::Attributed { mut mesh, mut attributes } => {
                let mut merged = mesh.named_attributes.clone();
                merged.merge_from(&attributes);
                mesh.named_attributes = merged.clone();
                attributes = merged;
                Ok((mesh, attributes))
            }
            other => {
                let mesh = Self::coerce_to_mesh(other)?;
                let attrs = mesh.named_attributes.clone();
                Ok((mesh, attrs))
            }
        }
    }

    pub(super) fn eval_node(
        &self,
        node_id: &str,
        external: &BTreeMap<String, PolyMesh>,
        visiting: &mut BTreeSet<String>,
        cache: &mut BTreeMap<String, GeoValue>,
    ) -> Result<GeoValue, String> {
        if let Some(cached) = cache.get(node_id) {
            return Ok(cached.clone());
        }
        if !visiting.insert(node_id.to_string()) {
            return Err(format!(
                "[CHECK] cycle detected in GeometryNodeGraph at node '{node_id}'"
            ));
        }
        let kind = self
            .nodes
            .get(node_id)
            .ok_or_else(|| format!("[CHECK] unknown GeometryNodeGraph node '{node_id}'"))?;

        let result = match kind {
            GeoNodeKind::Grid { .. } => eval_primitives::eval_grid(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::Cube { .. } => eval_primitives::eval_cube(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::UvSphere { .. } => eval_primitives::eval_uv_sphere(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::LineCurve { .. } => eval_primitives::eval_line_curve(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::ExternalMesh { .. } => eval_mesh::eval_external_mesh(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::Transform { .. } => eval_mesh::eval_transform(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::Subdivide { .. } => eval_mesh::eval_subdivide(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SubdivideMesh { .. } => eval_mesh::eval_subdivide_mesh(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::Solidify { .. } => eval_mesh::eval_solidify(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::MeshBevel { .. } => eval_mesh::eval_mesh_bevel(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::EdgeSplit { .. } => eval_mesh::eval_edge_split(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::DualMesh { .. } => eval_mesh::eval_dual_mesh(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SeparateComponents { .. } => eval_mesh::eval_separate_components(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::UvUnwrap { .. } => eval_mesh::eval_uv_unwrap(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::UvPackIslands { .. } => eval_mesh::eval_uv_pack_islands(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::CurveToMesh { .. } => eval_mesh::eval_curve_to_mesh(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::EdgePathsToCurves { .. } => eval_mesh::eval_edge_paths_to_curves(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::Boolean { .. } => eval_mesh::eval_boolean(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::DistributePointsOnFaces { .. } => eval_points::eval_distribute_points_on_faces(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::InstanceOnPoints { .. } => eval_points::eval_instance_on_points(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::RealizeInstances { .. } => eval_mesh::eval_realize_instances(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::JoinGeometry { .. } => eval_mesh::eval_join_geometry(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SetMaterialColor { .. } => eval_mesh::eval_set_material_color(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SetPosition { .. } => eval_attribute::eval_set_position(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::DeleteGeometry { .. } => eval_attribute::eval_delete_geometry(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::StoreNamedAttribute { .. } => eval_attribute::eval_store_named_attribute(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::ResampleCurve { .. } => eval_curve::eval_resample_curve(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::CurveToPoints { .. } => eval_curve::eval_curve_to_points(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::MeshToPoints { .. } => eval_curve::eval_mesh_to_points(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::Switch { .. } => eval_curve::eval_switch(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::CurvePrimitiveArc { .. } => eval_primitives::eval_curve_primitive_arc(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::CurvePrimitiveCircle { .. } => eval_primitives::eval_curve_primitive_circle(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::CurvePrimitiveStar { .. } => eval_primitives::eval_curve_primitive_star(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::CurvePrimitiveSpiral { .. } => eval_primitives::eval_curve_primitive_spiral(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::CurvePrimitiveBezierSegment { .. } => eval_primitives::eval_curve_primitive_bezier_segment(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::CurvePrimitiveQuadrilateral { .. } => eval_primitives::eval_curve_primitive_quadrilateral(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::FillCurve { .. } => eval_mesh::eval_fill_curve(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::FilletCurve { .. } => eval_curve::eval_fillet_curve(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::TrimCurve { .. } => eval_curve::eval_trim_curve(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::ReverseCurve { .. } => eval_curve::eval_reverse_curve(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SubdivideCurve { .. } => eval_curve::eval_subdivide_curve(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SetMaterial { .. } => eval_mesh::eval_set_material(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SetId { .. } => eval_attribute::eval_set_id(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SetShadeSmooth { .. } => eval_mesh::eval_set_shade_smooth(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::PointsToVertices { .. } => eval_curve::eval_points_to_vertices(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::ExtrudeMesh { .. } => eval_mesh::eval_extrude_mesh(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::ExtrudeMeshMode { .. } => eval_mesh::eval_extrude_mesh_mode(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::DeletePoints { .. } => eval_attribute::eval_delete_points(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::MeshPrimitiveCone { .. } => eval_primitives::eval_mesh_primitive_cone(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::MeshPrimitiveCylinder { .. } => eval_primitives::eval_mesh_primitive_cylinder(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::MeshPrimitiveIcoSphere { .. } => eval_primitives::eval_mesh_primitive_ico_sphere(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::MeshPrimitiveCube { .. } => eval_primitives::eval_mesh_primitive_cube(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::MeshPrimitiveCircle { .. } => eval_primitives::eval_mesh_primitive_circle(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::MeshPrimitiveLine { .. } => eval_primitives::eval_mesh_primitive_line(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::DistributePointsInGrid { .. } => eval_points::eval_distribute_points_in_grid(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::DistributePointsInVolume { .. } => eval_points::eval_distribute_points_in_volume(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::PointsToCurves { .. } => eval_curve::eval_points_to_curves(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::MeshToCurve { .. } => eval_mesh::eval_mesh_to_curve(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GeometryToInstance { .. } => eval_mesh::eval_geometry_to_instance(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::RenameAttribute { .. } => eval_attribute::eval_rename_attribute(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::RemoveAttribute { .. } => eval_attribute::eval_remove_attribute(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::BlurAttribute { .. } => eval_attribute::eval_blur_attribute(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::EvaluateOnDomain { .. } => eval_attribute::eval_evaluate_on_domain(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::TransferAttributeNode { .. } => eval_attribute::eval_transfer_attribute_node(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SampleIndexAttribute { .. } => eval_attribute::eval_sample_index_attribute(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::EvaluateAtIndex { .. } => eval_attribute::eval_evaluate_at_index(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SampleIndex { .. } => eval_attribute::eval_sample_index(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::StoreVectorAttribute { .. } => eval_attribute::eval_store_vector_attribute(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::StoreColorAttribute { .. } => eval_attribute::eval_store_color_attribute(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::StoreRotationAttribute { .. } => eval_attribute::eval_store_rotation_attribute(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SetPositionVector { .. } => eval_attribute::eval_set_position_vector(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SeparateVector { .. } => eval_mesh::eval_separate_vector(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::CombineVector { .. } => eval_mesh::eval_combine_vector(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SeparateColor { .. } => eval_mesh::eval_separate_color(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::CombineColor { .. } => eval_mesh::eval_combine_color(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SeparateRotation { .. } => eval_mesh::eval_separate_rotation(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::CombineRotation { .. } => eval_mesh::eval_combine_rotation(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::StoreCurveAttribute { .. } => eval_curve::eval_store_curve_attribute(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SetCurveHandleType { .. } => eval_curve::eval_set_curve_handle_type(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SetCurveHandles { .. } => eval_curve::eval_set_curve_handles(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SetCurveSplineType { .. } => eval_curve::eval_set_curve_spline_type(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::ExternalGreasePencil { .. } => eval_gp::eval_external_grease_pencil(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::CurvesToGreasePencil { .. } => eval_gp::eval_curves_to_grease_pencil(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GreasePencilToAttributedCurves { .. } => eval_gp::eval_grease_pencil_to_attributed_curves(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GreasePencilToCurves { .. } => eval_gp::eval_grease_pencil_to_curves(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SetGreasePencilColor { .. } => eval_gp::eval_set_grease_pencil_color(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SetGreasePencilOpacity { .. } => eval_gp::eval_set_grease_pencil_opacity(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SetGreasePencilSoftness { .. } => eval_gp::eval_set_grease_pencil_softness(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SetGreasePencilDepthMode { .. } => eval_gp::eval_set_grease_pencil_depth_mode(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SetGreasePencilStrokeVisibility { .. } => eval_gp::eval_set_grease_pencil_stroke_visibility(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SetGreasePencilFillId { .. } => eval_gp::eval_set_grease_pencil_fill_id(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SetGreasePencilDrawTime { .. } => eval_gp::eval_set_grease_pencil_draw_time(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GreasePencilMaterialInfo { .. } => eval_gp::eval_grease_pencil_material_info(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::NamedLayerSelection { .. } => eval_gp::eval_named_layer_selection(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::MergeLayers { .. } => eval_gp::eval_merge_layers(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::FieldAverage { .. } => eval_attribute::eval_field_average(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::FieldMin { .. } => eval_attribute::eval_field_min(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::FieldMax { .. } => eval_attribute::eval_field_max(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::CurvePrimitiveQuadraticBezier { .. } => eval_primitives::eval_curve_primitive_quadratic_bezier(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::MeshToVolume { .. } => eval_volume::eval_mesh_to_volume(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::VolumeToMesh { .. } => eval_volume::eval_volume_to_mesh(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::PointsToVolume { .. } => eval_points::eval_points_to_volume(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SdfSphereVolume { .. } => eval_volume::eval_sdf_sphere_volume(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SdfBoxVolume { .. } => eval_volume::eval_sdf_box_volume(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SeparateScale { .. } => eval_mesh::eval_separate_scale(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::CombineScale { .. } => eval_mesh::eval_combine_scale(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::EndpointSelection { .. } => eval_curve::eval_endpoint_selection(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::HairGroomCurves { .. } => eval_curve::eval_hair_groom_curves(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::CombineBundle { .. } => eval_bundle::eval_combine_bundle(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::JoinBundle { .. } => eval_bundle::eval_join_bundle(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SeparateBundle { .. } => eval_bundle::eval_separate_bundle(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::CombineList { .. } => eval_bundle::eval_combine_list(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GetListItem { .. } => eval_bundle::eval_get_list_item(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::Closure { .. } => eval_bundle::eval_closure(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::EvaluateClosure { .. } => eval_bundle::eval_evaluate_closure(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GridAdvect { .. } => eval_volume::eval_grid_advect(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GridClip { .. } => eval_volume::eval_grid_clip(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GridCurl { .. } => eval_volume::eval_grid_curl(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GridDivergence { .. } => eval_volume::eval_grid_divergence(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GridGradient { .. } => eval_volume::eval_grid_gradient(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GridLaplacian { .. } => eval_volume::eval_grid_laplacian(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GridMean { .. } => eval_volume::eval_grid_mean(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GridMedian { .. } => eval_volume::eval_grid_median(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GridPoisson { .. } => eval_volume::eval_grid_poisson(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GridPrune { .. } => eval_volume::eval_grid_prune(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GridDilate { .. } => eval_volume::eval_grid_dilate(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GridErode { .. } => eval_volume::eval_grid_erode(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GridTopologyBoolean { .. } => eval_volume::eval_grid_topology_boolean(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GridSample { .. } => eval_volume::eval_grid_sample(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GridVoxelInfo { .. } => eval_volume::eval_grid_voxel_info(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GridResample { .. } => eval_volume::eval_grid_resample(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GridMath { .. } => eval_volume::eval_grid_math(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GridDeactivate { .. } => eval_volume::eval_grid_deactivate(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GridToPoints { .. } => eval_volume::eval_grid_to_points(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::VolumeCube { .. } => eval_volume::eval_volume_cube(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SdfGridBoolean { .. } => eval_volume::eval_sdf_grid_boolean(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SdfOffset { .. } => eval_volume::eval_sdf_offset(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SdfFillet { .. } => eval_volume::eval_sdf_fillet(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SdfMeanCurvature { .. } => eval_volume::eval_sdf_mean_curvature(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SdfMean { .. } => eval_volume::eval_sdf_mean(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SdfMedian { .. } => eval_volume::eval_sdf_median(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SdfLaplacian { .. } => eval_volume::eval_sdf_laplacian(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::FieldToGrid { .. } => eval_volume::eval_field_to_grid(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::PointsToSdfGrid { .. } => eval_volume::eval_points_to_sdf_grid(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GridSampleIndex { .. } => eval_volume::eval_grid_sample_index(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GridSetBackground { .. } => eval_volume::eval_grid_set_background(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GridSetTransform { .. } => eval_volume::eval_grid_set_transform(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::RasterizePoints { .. } => eval_volume::eval_rasterize_points(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SimulationZone { .. } => eval_sim::eval_simulation_zone(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::RepeatZone { .. } => eval_sim::eval_repeat_zone(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::ForEachElement { .. } => eval_sim::eval_for_each_element(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::BakeGeometry { .. } => eval_sim::eval_bake_geometry(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::ImportObj { .. } => eval_sim::eval_import_obj(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::ImportStl { .. } => eval_sim::eval_import_stl(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::ImportCsv { .. } => eval_sim::eval_import_csv(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::ImportText { .. } => eval_sim::eval_import_text(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::ImportPly { .. } => eval_sim::eval_import_ply(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::ImportVdb { .. } => eval_sim::eval_import_vdb(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::ImportSpz { .. } => eval_sim::eval_import_spz(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::ToSparseVolume { .. } => eval_volume::eval_to_sparse_volume(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::ToDenseVolume { .. } => eval_volume::eval_to_dense_volume(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::XpbdSolver { .. } => eval_sim::eval_xpbd_solver(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GeometryProximity { .. } => spatial::eval_geometry_proximity(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::Raycast { .. } => spatial::eval_raycast(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::IndexOfNearest { .. } => spatial::eval_index_of_nearest(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SampleNearestSurface { .. } => spatial::eval_sample_nearest_surface(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::DeformCurvesOnSurface { .. } => spatial::eval_deform_curves_on_surface(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::DeformCurvesOnSurfaceRest { .. } => spatial::eval_deform_curves_on_surface_rest(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::ImageSource { .. } => spatial::eval_image_source(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::ImageInfo { .. } => spatial::eval_image_info(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SampleUvSurface { .. } => spatial::eval_sample_uv_surface(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::AccumulateField { .. } => spatial::eval_accumulate_field(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::AttributeStatistic { .. } => spatial::eval_attribute_statistic(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::FieldVariance { .. } => spatial::eval_field_variance(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::CaptureAttribute { .. } => spatial::eval_capture_attribute(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::DomainSize { .. } => spatial::eval_domain_size(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GetAttributeNames { .. } => spatial::eval_get_attribute_names(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SortElements { .. } => spatial::eval_sort_elements(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SplitToInstances { .. } => spatial::eval_split_to_instances(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::InstancesToPoints { .. } => spatial::eval_instances_to_points(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SetInstanceTransform { .. } => spatial::eval_set_instance_transform(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::TranslateInstances { .. } => spatial::eval_translate_instances(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::RotateInstances { .. } => spatial::eval_rotate_instances(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::ScaleInstances { .. } => spatial::eval_scale_instances(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::BoundingBox { .. } => spatial::eval_bounding_box(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::ConvexHull { .. } => spatial::eval_convex_hull(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::Delaunay2D { .. } => spatial::eval_delaunay_2d(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::Triangulate { .. } => spatial::eval_triangulate(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::MergeByDistance { .. } => spatial::eval_merge_by_distance(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::MergePoints { .. } => spatial::eval_merge_points(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SetPointCloudType { .. } => spatial::eval_set_point_cloud_type(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::FaceGroupBoundaries { .. } => spatial::eval_face_group_boundaries(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SetGeometryName { .. } => spatial::eval_set_geometry_name(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::GeometryMaterials { .. } => spatial::eval_geometry_materials(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::ScaleElements { .. } => spatial::eval_scale_elements(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::FlipFaces { .. } => spatial::eval_flip_faces(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SeparateGeometry { .. } => spatial::eval_separate_geometry(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::DuplicateElements { .. } => spatial::eval_duplicate_elements(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::ClusterByConnected { .. } => spatial::eval_cluster_by_connected(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::ClusterByDistance { .. } => spatial::eval_cluster_by_distance(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::ShortestEdgePaths { .. } => spatial::eval_shortest_edge_paths(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::ConstructCurves { .. } => spatial::eval_construct_curves(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SampleCurve { .. } => spatial::eval_sample_curve(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::CurveLength { .. } => spatial::eval_curve_length(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SetCurveRadius { .. } => spatial::eval_set_curve_radius(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SetCurveTilt { .. } => spatial::eval_set_curve_tilt(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SetPointRadius { .. } => spatial::eval_set_curve_radius(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SetNurbsOrder { .. } => spatial::eval_set_nurbs_order(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SetNurbsWeight { .. } => spatial::eval_set_nurbs_weight(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SetSplineCyclic { .. } => spatial::eval_set_spline_cyclic(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::SetSplineResolution { .. } => spatial::eval_set_spline_resolution(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::InputSceneTime { .. } => spatial::eval_input_scene_time(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::OffsetPointInCurve { .. } => spatial::eval_offset_point_in_curve(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::MaterialReplace { .. } => spatial::eval_material_replace(self, node_id, kind, external, visiting, cache),
            GeoNodeKind::CombineMatrix { .. }
            | GeoNodeKind::MatrixMultiply { .. }
            | GeoNodeKind::MatrixInvert { .. }
            | GeoNodeKind::MatrixTranspose { .. }
            | GeoNodeKind::MatrixDeterminant { .. }
            | GeoNodeKind::MatrixTransformPoint { .. }
            | GeoNodeKind::MatrixProjectPoint { .. }
            | GeoNodeKind::InputString { .. }
            | GeoNodeKind::StringLength { .. }
            | GeoNodeKind::StringFind { .. }
            | GeoNodeKind::StringFormat { .. }
            | GeoNodeKind::StringMatch { .. }
            | GeoNodeKind::StringReplace { .. }
            | GeoNodeKind::StringReverse { .. }
            | GeoNodeKind::StringSetCase { .. }
            | GeoNodeKind::StringSlice { .. }
            | GeoNodeKind::StringSplit { .. }
            | GeoNodeKind::StringJoin { .. }
            | GeoNodeKind::StringToValue { .. }
            | GeoNodeKind::ValueToString { .. }
            | GeoNodeKind::SpecialCharacters { .. }
            | GeoNodeKind::StringToCurves { .. }
            | GeoNodeKind::ListLength { .. }
            | GeoNodeKind::SortList { .. }
            | GeoNodeKind::FilterList { .. }
            | GeoNodeKind::FieldToList { .. }
            | GeoNodeKind::GetBundleItem { .. }
            | GeoNodeKind::StoreBundleItem { .. }
            | GeoNodeKind::ClosureToList { .. } => {
                function_ops::eval_function_op(self, node_id, kind, external, visiting, cache)
            }
            GeoNodeKind::MenuSwitch { inputs, menu_index } => {
                let sel = inputs.get(*menu_index).ok_or_else(|| {
                    format!("[CHECK] MenuSwitch index {menu_index} out of range ({} inputs)", inputs.len())
                })?;
                self.eval_node(sel, external, visiting, cache)
            }
            GeoNodeKind::IndexSwitch { inputs, index } => {
                let sel = inputs.get(*index as usize).filter(|_| *index >= 0).ok_or_else(|| {
                    format!("[CHECK] IndexSwitch index {index} out of range ({} inputs)", inputs.len())
                })?;
                self.eval_node(sel, external, visiting, cache)
            }
            GeoNodeKind::Viewer { input } => self.eval_node(input, external, visiting, cache),
            GeoNodeKind::Warning { input, .. } => self.eval_node(input, external, visiting, cache),
            GeoNodeKind::ObjectInfo { object_key } => external
                .get(object_key)
                .map(|m| GeoValue::Mesh(m.clone()))
                .ok_or_else(|| format!("[CHECK] ObjectInfo: unknown external object '{object_key}'")),
            GeoNodeKind::SelfObject { input } => self.eval_node(input, external, visiting, cache),
            GeoNodeKind::NodeGroup { subgraph, input } => {
                eval_node_group(subgraph, input, self, external, visiting, cache)
            }
            GeoNodeKind::Points { .. } => {
                points_primitive::eval_points_primitive(self, node_id, kind, external, visiting, cache)
            }
            GeoNodeKind::SetMeshNormal { .. } => {
                set_mesh_normal::eval_set_mesh_normal(self, node_id, kind, external, visiting, cache)
            }
            GeoNodeKind::StoreNamedVectorAttribute { .. } => {
                set_mesh_normal::eval_store_named_vector_attribute(self, node_id, kind, external, visiting, cache)
            }
            GeoNodeKind::StoreNamedColorAttribute { .. } => {
                set_mesh_normal::eval_store_named_color_attribute(self, node_id, kind, external, visiting, cache)
            }
            GeoNodeKind::EdgeVertices { .. } => {
                set_mesh_normal::eval_edge_vertices(self, node_id, kind, external, visiting, cache)
            }
        };
        let result = result?;

        visiting.remove(node_id);
        cache.insert(node_id.to_string(), result.clone());
        Ok(result)
    }
}
